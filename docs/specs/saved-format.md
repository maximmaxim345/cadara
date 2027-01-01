# Saved format: files, versions, compression, drags, user data, recovery

Scope: how projects are stored and shared, and how they stay readable after
0.1. The file layout, the format version, the migration plan, compression,
one stored change per drag, per-user saved state (`PersistentUserData`), the
draft recovery file, what merging does to sketches, the library state,
saving when a browser page goes away, and two writers of one project.

Builds on: the CRDT log of the `project` crate, attachments
(attachments-and-step-import.md), step drafts (sketch.md).

## Before this spec

- A project is one `<name>.cadara` file: `serde_json` of `Project` (`user`,
  `session`, `branch`, `lamport_clock`, `uuid`, `log: Vec<LogEntry>`). A
  view is the log replayed through `DataSection::apply`. Only `Transaction`
  and `UserTransaction` args carry module data, as `{"module": <uuid>,
  "data": ...}`. No data section state is ever stored.
- `storage::files` rewrites the whole file on every autosave (`write_atomic`
  natively, one `IndexedDB` record in the browser). The Projects page lists
  `.cadara` files in the root (Personal) and in each visible subfolder (a
  collection) and reads every project fully. Attachments sit in the shared
  `.library/attachments/<blake3>` store. Export zips `project.json` with the
  attachments.
- No version anywhere. `user` and `session` are runtime state but are saved.
  `wall_clock` is a `SystemTime` struct (about 60 bytes per entry).
- A test project: 98 KB, 52 entries. UUID strings are 46% of it
  (1185 occurrences of 143 distinct ids). One reference image drag is one
  entry with 62 `SetPlacement` changes, 18 KB.

## 1. Files

- `.hinagata` is the zip users share and import. Before the app was called
  Hinagata its name ended with `.cadara`. Import takes both, and the
  contents are the same. It holds `project.log`
  (stored without zip compression, it is compressed already) plus
  `attachments/<blake3>` for the attachments the log uses. Never a
  `draft.recovery`. If the log read for export differs from the one this
  window opened or saved, export stops and asks to reopen the project.
  Opening a `.hinagata` imports it like Import does.
- In the projects folder each project is a folder `<name>/` holding
  `project.log` and, while a draft is open, `draft.recovery` (section 7).
  What waits for entries of others, what a viewer keeps to themselves and
  what hosting and joining need are up to four more files of this device
  (section 14.16).
  Once the desktop app wrote the log, the folder also holds an empty
  `project.lock`, once it kept a draft an empty `draft.lock`, the locks of
  section 12, and after an upgrade `backups/` (section 3). None is read
  when a project opens or lists, none goes into a `.hinagata` export or a copy
  of the project, and the browser has none of these files (its copy is a
  record, its check a marker).
- Once the app listed or wrote a project, its folder also holds
  `card.cache` (a record at that path in the browser): what the project's
  card on the Projects page shows (its documents with their names, kinds,
  edit times and inline parts, and its folders), the BLAKE3 hash of the
  `project.log` bytes it was read from, keyed with the projects root's
  card key, the layout version of the file itself, the format and
  module versions of the build that read it, and the user whose open branch
  it shows. The card key is 32 random
  bytes in `.library/card.key`, made by the first card the root keeps. A
  listing takes a card from the file only when all of them equal its own and
  the keyed hash of the stored log, and otherwise reads the log as before
  and writes the file again. A card copied in from another projects root
  or another machine, made by hand without the key or damaged is
  therefore read again, as is every card once the key is lost. It is
  written after the log, by autosave and by a listing, never for a
  project the listing can't open, and a failure to write it or the key is
  logged and ignored, also in the browser, where neither is retried nor
  shown as a save error. In the browser it can land before a log write
  that waits behind another, and until that log lands it names a log not
  stored, so it counts as stale. It is a cache and nothing else: it is not
  read when a project opens, it is not part of a `.hinagata` export, a
  backup or a copy the app makes of the project, and it is outside the
  compatibility promise of section 11. Deleting it only makes the next
  listing slower, a build without it ignores it, and a build that changes
  what it holds raises its layout version. What it can still do: whoever
  can write into the projects root can read the key and write a card that
  shows other documents than the log holds, or none of the error of a log
  that can't be read, until the log changes. Opening the project always
  reads the log.
  The version lives inside the file, never in a file name. The browser
  build uses the same paths as records.
- Projects page: a visible folder in the root holding `project.log` is a
  Personal project, any other visible folder in the root is a collection,
  and a folder holding `project.log` inside a collection is one of its
  projects. The folder name is the project name. New projects and imports
  take `<name>`, then `<name> (2)`, ... as `free_project_path` does today.
  Rename renames the folder. A card is reread when the modification time of
  its `project.log` changes, from `card.cache` while that names the
  stored log, and recents in `.library/state.json` key the
  project by its folder path. Loose `.hinagata` and `.cadara` files in the
  projects folder are not listed.
- The projects root is `~/Hinagata`, on Windows `%USERPROFILE%\Hinagata`.
  Before the app's rename it was `CADara` at the same place, and the app
  never moves or copies what lies there. Each start looks where the user has
  projects, not counting the example `Examples`:
  - `~/Hinagata` holds one: that folder, also when `~/CADara` holds some.
  - Otherwise `~/CADara`, when it holds one, can't be read, is a link (its
    drive may be away) or is the only one with a `.library` while
    `~/Hinagata` is no link.
  - Otherwise `~/Hinagata`.

  So once the user closes the app and renames the whole folder, the next
  start uses `~/Hinagata`. The Flatpak may only reach `~/Hinagata` and sees
  no `~/CADara`. In the browser the root keeps its old name, since each
  record is stored under its whole path and nobody sees it.
- `.library/building/` holds what each running desktop window builds, one
  file per window, for the start after a crash (`pending-nodes.md`, After
  the app closed during a build). Never in a project, an export or the
  browser.
- Attachments stay in the shared `.library/attachments/<blake3>` store until
  no log names them (`attachments-and-step-import.md`, Files nothing uses),
  since its blobs are content addressed and written once (deduplicated
  across projects), and in the browser they live outside the file mirror,
  so a folder rename (which moves only mirror records) would not move them.
  Cost: a project folder copied or moved elsewhere by hand comes without its
  attachments, so sharing and putting away go through `.hinagata`. Those of a
  deleted project stay until a sweep removes them 30 days after it first
  found them unused.
- `.library/reads/<blake3>` holds what was read from a large attachment, so
  the next session need not read it. It is a cache outside the compatibility
  promise: any version may drop it and read the file again
  (`attachments-and-step-import.md`, What was read from a large file).
- The store deflates each attachment with the same codec as `project.log`
  (a zlib stream, no prefix), since STEP files are text and shrink a lot.
  A file of 256 KB or more that doesn't shrink, like a photo, goes into the
  stream as stored blocks, which every reader of zlib takes. Parts of 32 KB from
  its start, middle and end tell: all three stay above 95% of their size.
  The name stays the BLAKE3 hash of the uncompressed bytes, so ids and
  dedup do not change, and a read inflates and checks the hash. The
  `.hinagata` zip keeps deflating attachments as today.

## 2. Format version

- `project.log` starts with an 8 byte prefix: `CADARA` and a `u16` little
  endian format version, followed by the compressed body. The version is
  outside the compressed body so a reader can refuse a newer file, or a
  later version can change the compression or encoding, without guessing.
- The body is one JSON object: `modules` (a map of module UUID to the module
  version the log's args are written in, for every module the log uses),
  `uuid`, `log`. Version 1 also held `branch` and `lamport_clock` (section
  14).
- The format version bumps for any change to the prefix, the compression, the
  encoding, the body, `LogEntry`, `LogPayload` or `Change`. It was `1` from
  0.1 to the user test build of 2026-11-30 and on, and is `2` since history,
  branches and fixed ids (section 14). Every change needs a migration and a
  bump (section 11).
- A module's version is `Module::version() -> u32`, kept in the
  `ModuleRegistry`. It bumps for any change to the serialized form of its
  `PersistentData::Args`, `PersistentUserData::Args` or `Draft` and for any
  change to what stored args mean when applied. Additions bump it too: a
  new field with a default or a new variant raises the version without a
  migration step, so a build that does not know the addition refuses the
  file instead of dropping what it does not know and saving the file
  without it, and the sync handshake catches it. Session and shared args
  are never stored, they only matter to the handshake.
- Module versions so far, 1 and 2 the same for the Modeling and Assembly
  modules, later ones naming theirs (Materials starts at 1, section 15, and
  section 14.9 has those of Branches). The
  Drawing module (`drawings.md`) is at version 5. Version 2 added the exploded
  view a view shows (`Shows::Model::explosion`, `SetExplosion`), version 3
  dimensions, notes and center marks, version 4 the order of sheets (`MoveSheet`),
  tolerances and own text of dimensions, the parts a view leaves out and center lines,
  version 5 sections (`Shows::Section`, `SetCutLine`, `SetFlipped`, `SetPartWhole`), parts
  lists (`AddPartsTable`, `EditPartsTable`, `RemovePartsTable`) and which side a dimension
  measures of what a section cuts (`ItemRef::cut`),
  and older args read unchanged. A project
  lists only the modules whose data it holds, so one without a drawing still
  opens in builds without that module:
  - 1: the user test build of 2026-11-30 (8a68e48ac).
  - 2: everything added after it up to 2026-12-20 (the Combine and Coil
    steps and their names, twin names, Datum planes at an angle and
    midway, hole tips, sketch points, edge references and extents up to a
    datum plane, regular polygons, sketch fillets, offsets and the Equal
    distance constraint, sweep chains, guides, twist, taper and
    orientation, loft centerlines, revolve extents, taken over region
    keys, parameters, expressions and overrides in assemblies, joint
    limits and cylinder end snaps, the flags of section 11, the saved
    view's `window` and `face_view`, the assembly draft's
    `parameters_only`). Version 1 args and drafts read unchanged.
  - 3 of the Part module: `owns_faces` of `Extrude`, `Revolve` and `Loft`
    (section 11).
  - 4 of the Part module: `oriented` of an `Axis` (section 11).
  - 5 of the Part module: `ExtrudeExtent::UpToNextBackward` (section 11).
  - 6 of the Part module: the Fix constraint (`sketch.md`).
  - 7 of the Part module: the Collinear constraint (`sketch.md`).
  - 8 of the Part module: a sketch pattern may copy projected edges
    (`docs/specs/sketch-patterns.md` section 6). No stored form changed, so
    older args and drafts read unchanged, but an older build drops such a
    source from its pattern when it replays the change. No older build
    stored one: each refused projected edges as sources.
  - 9 of the Part module: the Rib step and its names. An assembly joint
    can hold a rib's name too, but the project then holds the part's log,
    so an older build refuses it by its version of the Part module.
  - 10 of the Part module: the Draft step (`draft.md`).
  - 11 of the Part module: the Taper angle of an Extrude (`sketch.md`
    section 7).
  - 12 of the Part module: Datum planes through three points, through a
    line and a point and along a cylinder.
  - 13 of the Part module: the screw size of a Hole (`hole.md`).
  - 14 of the Part module: the thread of a Hole (`hole.md`).
  - 15 of the Part module: the material of a body (section 16).
  - 16 of the Part module: the further sets of a Fillet, each with its own
    radius.
  - 17 of the Part module: a Fillet radius that changes along its edge.
  - 18 of the Part module: the round edge a Hole follows (`hole.md`).
  - 19 of the Part module: datum axes and points and the axis and point
    fields holding them.
  - 20 of the Part module: sweep paths along edges and through several
    sketches (`along`).
  - 21 of the Part module: round sweep profiles (`round`).
  - 22 of the Part module: folders of the Design tree (section 18). Older
    args and drafts read unchanged.
  - 23 of the Part module: the Delete face step (`delete-face.md`).
  - 24 of the Part module: the Offset face step (`offset-face.md`).
  - 25 of the Part module: the Thicken step (`thicken.md`).
  - 26 of the Part module: the marks of picked pieces of cut bodies (`Step::piece_marks` and the
    change `ModelingTransaction::MarkPieces`, which replaces all marks of a
    step, `naming.md` section 16). A mark holds the id of the piece, faces
    and its center, and the piece is found by the faces first, then by the
    center, then by the stored id with a warning. When two users pick into
    the Target and the Tools of a Combine at once, the marks of the later
    change stay, and the other body counts as unmarked. Older args and
    drafts read unchanged. A step without marks builds the same shape as
    before.
  - 27 of the Part module: the open Move dialog of a sketch in a kept draft
    (`sketch-transform.md`). Older args and drafts read unchanged.
  - 28 of the Part module: `Sketch::settles` with the change that sets it,
    `SketchChange::SettleCopies`, and `SketchPattern::mixed_ids` (both
    section 11). Older args and drafts read unchanged.
  - 29 of the Part module: splines in sketches with their points and both
    ends of their arms (`docs/specs/sketch-splines.md`). Older args and
    drafts read unchanged.
  - 30 of the Part module: a Chamfer of two distances or of a distance and
    an angle. Older args and drafts read unchanged.
  - 31 of the Part module: how a body is laid flat (`flat_patterns`, set by
    `SetFlatPattern`, `flat-pattern.md`). The changes of a Part without any
    are saved as before. Older args and drafts read unchanged.
  - 32 of the Part module: the Lid step (`lid.md`). Older args and drafts read
    unchanged.
  - 33 of the Part module: the snap of a Lid with the names of its faces
    (`lid.md`). Older args and drafts read unchanged.
  - 34 of the Part module: `RegionRef::must_keep_half` (section 11). Older
    args and drafts read unchanged.
  - 35 of the Part module: a projected edge may be of any shape on the
    sketch plane (`docs/specs/sketch.md` section 7). What is saved is the
    same reference to the edge, but an older build fails the sketch over
    one that is no line, circle or arc.
  - 36 of the Part module: texts in sketches (`docs/specs/sketch-text.md`).
    Older args and drafts read unchanged.
  - 37 of the Part module: ellipses and elliptical arcs in sketches
    (`docs/specs/sketch-ellipses.md`), and a circle seen at a slant projects
    as one. Older args and drafts read unchanged.
  - 38 of the Part module: a point may be held on a spline, a projected curve
    or an ellipse, and a Tangent may name any two curves
    (`docs/specs/sketch-splines.md`, Points and Tangents along it). They are
    the constraints saved before with other curves in them, which an older
    build doesn't hold. Older args and drafts read unchanged. Trim replaces
    the whole list of a spline's points (`SetEntity`), so a point another
    writer added to the curve before seeing the cut stays in the sketch as a
    loose point.
  - 39 of the Part module: an offset may copy splines, projected curves and
    ellipses (`docs/specs/sketch-offset.md`). What is saved is the same
    pattern, but an older build makes no copy of such a source. Older args
    and drafts read unchanged.
  - 40 of the Part module: a text may use a font file attached to the project
    (`SketchFont::File`), stand on an arc or a spline and be turned to its
    other side (`SketchText::turned`, left out while false, and
    `TextChange::Turned`) (`docs/specs/sketch-text.md`). A text not turned
    runs the way its curve is stored and stands on the left of it: a line
    from its start to its end, an arc counterclockwise and so on the inside,
    a spline from its first point on. A turned one runs the other way and
    stands on the right. The build only reads the field, it never works the
    side out from where the curve lies. Older args and drafts read
    unchanged.
  - 41 of the Part module: the circle an arc was trimmed from
    (`SetFromCircle`, `Sketch::from_circles`). Older args and drafts read
    unchanged.
  - 42 of the Part module: the dimension on the other side of a spline's arm
    (`docs/specs/sketch-splines.md`). Older args and drafts read unchanged.
  - 43 of the Part module: `unsolved` in what a `DeleteParameter` stores
    (section 13). Older args and drafts read unchanged.
  - 44 of the Part module: the Align of a Move (`align.md`). Older args and
    drafts read unchanged.
  - 45 of the Part module: the Gear step and its names. An assembly joint
    can hold a gear's name too, but the project then holds the part's log,
    so an older build refuses it by its version of the Part module. Older
    args and drafts read unchanged.
  - 46 of the Part module: where a pick lay (`RefSelector::Near`, section
    11). Older args and drafts read unchanged.
  - 47 of the Part module: fractions with a unit, whole numbers with a
    fraction and `"` in the text of an expression (`sketch.md` section 6),
    which an older build can't read. Every text of an older version that
    evaluated keeps its value, so older args and drafts read unchanged.
  - 48 of the Part module: the Contour flange step and its names. Older args
    and drafts read unchanged.
  - 49 of the Part module: the Flange step and its names. Older args and
    drafts read unchanged.
  - 50 of the Part module: the Convert to sheet step and its names. Older args
    and drafts read unchanged.
  - 51 of the Part module: the mark of a sketch that keeps its size
    (`dxf-import.md`, `Sketch::real_size` with `SketchChange::KeepSize`).
  - 52 of the Part module: `Loft::points` and the name of a loft's tip.
    Older args and drafts read unchanged.
  - 53 of the Part module: `Loft::closed`, off in a loft saved without it.
    Older args and drafts read unchanged.
  - 54 of the Part module: `Loft::follows_turns` (section 11). Older args
    and drafts read unchanged.
  - 55 of the Part module: `Loft::start` and `Loft::end`, the end
    conditions of a loft (`sweep-loft.md`). Older args and drafts read
    unchanged.
  - 56 of the Part module: `Loft::makes_planes` (section 11). Older args
    and drafts read unchanged.
  - 57 of the Part module: sweeps along part of their path (`part`) and
    the step number `Share`. Older args and drafts read unchanged.
  - 58 of the Part module: the Split step (`split.md`) and the names of
    its pieces. Older args and drafts read unchanged.
  - 59 of the Part module: the Scale step (`scale.md`) and its factor as
    an input an expression can set. Older args and drafts read unchanged.
  - 60 of the Part module: `Step::joins_touching` (section 11). Older args
    and drafts read unchanged.
  - 61 of the Part module: heat-set inserts, wood screws, nuts and D
    shafts as the size of a Hole, its hexagon and D shapes and the edge
    and direction they line up with (`hole.md`). Older args and drafts
    read unchanged.
  - 62 of the Part module: the place of a Hole on a cylinder (`hole.md`).
    Older args and drafts read unchanged.
  - 63 of the Part module: the Gap of a Combine (`combine.md`). Older args
    and drafts read unchanged.
  - 64 of the Part module: the Type and Back of a Gear (`kind`, `back`,
    `SetType`, `SetBack`), its Back as an input an expression can set
    (`Number::Back`) and the names of the faces away from its teeth
    (`GearBack`). Older args and drafts read unchanged.
  - 65 of the Part module: the Thread step and its names (`thread.md`).
    Older args and drafts read unchanged.
  - 66 of the Part module: the Jar lid kind of a Thread and the names of
    its ridge (`thread.md`). Older args and drafts read unchanged.
  - 67 of the Part module: the Move face step (`move-face.md`).
  - 68 of the Part module: `Import::placed_as_written` (section 11). Older
    args and drafts read unchanged.
  - 69 of the Part module: one part of a STEP file (`Import::part`). Older
    args and drafts read unchanged.
  - 70 of the Part module: a new file for an Import step (`Import::names` with the
    attachment it refers to, `ImportChange::ReplaceFile`). Older args and
    drafts read unchanged.
  - 71 of the Part module: STL files (`Import::format`, left out of a STEP file).
    Older args and drafts read unchanged.
  - 72 of the Part module: moves of a Move step that hold only the numbers
    they changed (`MoveNumbers`). `SetPlacement`, which holds the whole
    placement, stays and applies as before. Older args and drafts read
    unchanged.
  - 73 of the Part module: moves of a reference image that hold only the
    numbers they changed (`MoveNumbers`), and the plane and the offset of a
    sketch apart (`SetBase`, `SetOffset`). `SetPlacement` and `SetPlane`,
    which hold all of it, stay and apply as before. Older args and drafts
    read unchanged.
  - 74 of the Part module: the bounds on the work of a replay (section 11)
    and on what a change of another peer may hold (`sync.md` section 7). A
    rename leaves no expression longer than its bound, and one that follows
    a rename made apart names the parameter as gone where the new name would.
    Older args and drafts read unchanged.
  - 75 of the Part module: the second direction of a linear Pattern
    (`second` of `Pattern::Linear`), left out while it has none. The names of
    its copies count each further row from the next multiple of 65536, so a
    copy keeps its name when a count changes. Older args and drafts read
    unchanged.
  - 76 of the Part module: `Place::whole_circle` (section 11), left out while
    false. Older args and drafts read unchanged.
  - 77 of the Part module: `RegionRef::whole_sketch` (section 11), left out
    while false. Older args and drafts read unchanged.
  - 78 of the Part module: `ClearBody`, which drops the name or the material
    of a body (section 16). Older args and drafts read unchanged.
  - 79 of the Part module: `SweepGuide::scales_from_profile` and
    `Drill::both_ways` (section 11), left out while false. Older args and
    drafts read unchanged.
  - 3 of the Assembly module: Planar joints with their limits across the
    axis. Older args and drafts read unchanged.
  - 4 of the Assembly module: Ball joints with their tilt and its limit.
    Older args and drafts read unchanged.
  - 5 of the Assembly module: patterns of placed parts (`AddPattern`,
    `EditPattern`, `RemovePattern` and the drafted pattern). Older args and
    drafts read unchanged.
  - 6 of the Assembly module: exploded views (`Assembly::explosions`,
    `AddExplosion`, `EditExplosion`, `RemoveExplosion` and the draft of the
    Explode dialog, `assembly.md` section 12). Older args and drafts read
    unchanged.
  - 7 of the Assembly module: `exploded` in the state of a named view
    (`named-views.md` section 2). Older args and drafts read unchanged.
  - 8 of the Assembly module: `evenly` of an exploded view's step
    (`ExplodeStep`, `assembly.md` section 12), left out while false. Older
    args and drafts read unchanged.
  - 9 of the Assembly module: `Joint::together`, left out of the file while
    it is off, and the change `SetTogether`. A joint saved without it keeps
    the loop solve of version 2 for its whole assembly. Older args and
    drafts read unchanged.
  - 10 of the Assembly module: `Instance::flexible`, left out of the file
    for a rigid instance, and the changes `SetFlexible`, on or off, and
    `SetPosition`, one number of one joint. An instance saved
    without it is rigid, as before. `Snap::turned`, how the frame of a
    joint's snap is turned against the one its geometry gives, left out
    while nothing is. `Make flexible` and `Make rigid` write it
    (`assembly.md` section 14) with the changes `SetFirst` and `SetSecond`,
    computed beforehand, so replaying asks the kernel nothing. Older
    args and drafts read unchanged.
  - 11 of the Assembly module: `Assembly::motion_links`, left out of the
    file while there are none, the changes `AddMotionLink`,
    `EditMotionLink` and `RemoveMotionLink`, and the draft of a motion
    link. Older args and drafts read unchanged.
  - 12 of the Assembly module: `Assembly::units`, left out of the file for
    millimeters and degrees, and the changes `SetLengthUnit` and
    `SetAngleUnit`. Every size stays stored in millimeters and every angle
    in degrees. The inline parts show in these units, and their own `units`
    is no longer read. Moving one to its own document writes them to it.
    Older args and drafts read unchanged.
  - 13 of the Assembly module: `LinkedMotion::teeth`, the teeth of the two
    gears a link's numbers came from, left out where they were typed. A link
    saved without it warns of no changed teeth. Older args and drafts read
    unchanged.
  - 14 of the Assembly module: patterns filling holes (the kind `Holes`,
    `SetJoint` and the key of a copy in a hole). Older args and drafts
    read unchanged.
  - 15 of the Assembly module: where a pick of a joint's snap lay
    (`RefSelector::Near`, section 11). Older args and drafts read
    unchanged.
  - 16 of the Assembly module: joint snaps at the center of a sphere. Older
    args and drafts read unchanged.
  - 17 of the Assembly module: fractions with a unit, whole numbers with a
    fraction and `"` in the text of an expression (`sketch.md` section 6),
    which an older build can't read. Every text of an older version that
    evaluated keeps its value, so older args and drafts read unchanged.
  - 18 of the Assembly module: the parts a user hid inside placed Assemblies
    (`SetHiddenInside` in the user data, the ids of the instances from the
    Assembly down to the part, and whether it is hidden). Older args and
    drafts read unchanged.
  - 19 of the Assembly module: STEP files as Assemblies (`Assembly::files`
    with `AddFile` and `Instance::origin`). Older args and drafts read
    unchanged.
  - 20 of the Assembly module: a new file for an imported Assembly (`ReplaceFile`,
    `InstanceChange::SetOrigin`). Older args and drafts read unchanged.
  - 21 of the Assembly module: moves of a placed part that hold only the
    numbers they changed (`MoveNumbers`), as in version 72 of the Part
    module. Older args and drafts read unchanged.
  - 22 of the Assembly module: the same bounds as 74 of the Part module.
    Older args and drafts read unchanged.
  - 23 of the Assembly module: `Place::whole_circle` in the snaps of joints, as
    in 76 of the Part module. Older args and drafts read unchanged.
  - 24 of the Assembly module: changes of the parameters a placed part sets
    for itself that hold only those they changed
    (`InstanceChange::ChangeOverrides`, a value or none for one that follows
    the part again). `SetOverrides`, the whole table, is no longer written
    and applies as before. Older args and drafts read unchanged.
- Versions of the project info module (section 17):
  - 1: descriptions.
  - 2: tags. Version 1 changes read unchanged.
- No version per entry: after migration on open (below) a file is always
  written at one set of versions, so the header covers every entry.
- Opening a file whose format or module version is newer than the app's, or
  that holds data of a module the app doesn't know, fails with "This project
  was saved by a newer Hinagata. Update Hinagata to open it.", on the web with
  "Reload the page to open it." instead. The project's files stay as they
  are. Tests: `crates/cadara/tests/newer_project.rs`.
- Format cleanups in this branch: `user` and `session` leave the file (the app
  sets the user on open, the session is reset on open already), `wall_clock`
  becomes a required `u64` of milliseconds since the epoch, the
  `#[serde(default)]`s on `LogEntry` go.
- Encoding and decoding move into `project` (`Project::to_bytes`,
  `Project::from_bytes` with the registry), since the migration and a future
  sync layer need the same code. `storage::files` keeps storage and the archive.
- Projects from before the user test build of 2026-11-30 may stop opening:
  no conversion script for them. Projects from that build on keep
  opening (section 11).

## 3. Migration after 0.1

- On open, an older file is upgraded in memory: the body is parsed into a
  `serde_json::Value`, `project` upgrades its own structure one format version
  at a time, then each `Transaction` args value goes through its module's
  `Module::migrate_args(from_version, &mut Value)` step by step (a
  `UserTransaction`'s through `migrate_user_args`), then the typed
  deserializer runs. Files already at the current versions skip the `Value`
  pass. A recovery file's drafts go through their module's `migrate_draft`
  the same way.
- A migration must keep replay equivalent: the migrated log replayed by the
  new code builds the same `PersistentData` as the old log replayed by the old
  code. Entry keys `(lamport, session)` and order never change, so replicas
  that migrate the same entries still converge. Geometry is recomputed, so
  identical data is guaranteed, identical shapes are not (a newer OCCT may
  differ).
- The full history is kept and migrated, never compacted.
- The file is rewritten at the new versions on the next autosave, as today
  only edits write: opening, building and looking write nothing
  (`Project::load` reports the upgrade, `Autosave` keeps it). While the
  copy is still due, user state alone (the camera, shown and hidden steps,
  section 6) waits for a real change and is written with it, so opening an
  older project, looking around and quitting leaves its file as it was.
  Before that
  first write the stored log is copied once to `backups/<date>.log` in the
  project folder, `<date>` the UTC day of the write as `YYYY-MM-DD`, and
  `backups/<date> (2).log` and on when that name is taken, so a copy is
  never overwritten. Every upgrade keeps one copy and nothing removes them:
  they go with the project folder when the project is deleted. In the
  browser the copy is a record at the same path, stored in the transaction
  that stores the upgraded log (section 12).
- Only `project.log` is copied. A `draft.recovery` of the older version is
  migrated when read and rewritten at the new versions only when a draft
  changes, which keeps no copy and leaves the log alone. An older build
  meeting the upgraded recovery file reports its drafts and drops them
  (section 11).
- A copy that can't be written blocks the write: the log stays as it was,
  the project stays open and editable in memory, and the file banner says
  "The project was not saved, since its old version could not be kept for
  older versions of Hinagata: <reason>." Autosave tries again like after any
  failed write, and the first write that goes through keeps the copy.
  Every retry copies to the same `backups/` name, so failed tries leave at
  most one copy.
- Natively, closing the window or quitting while a write fails keeps a
  project with real changes not yet written (more than user state like the
  camera, section 6) as a new project `<name> (<YYYY-MM-DD HH-MM>)` beside
  it, open drafts included, like a window that can't join (section 12),
  and the original stays as it was. An open draft that its recovery file
  doesn't hold as it is now (section 7), or whose project's folder is gone,
  counts as such a change, also with nothing else to write. A dialog that
  was cancelled does not. The copy lists first under Recent projects. While
  such changes wait, the banner of the failed write adds
  "If you close Hinagata now, it will try to save a copy next to the original
  project." When the copy fails too, the window stays open and the banner
  says "Hinagata couldn't save a copy either. If you close again and saving
  still fails, you'll lose your changes." The next close tries both again and then
  closes. When the project's folder is gone, since another window or app
  deleted or moved it, the banner says so in place of the error of the
  disk: "“<name>” was deleted or moved in another window or app. Your
  changes are still open here. When you close Hinagata, it will try to save
  them as a new project named “<name>” followed by the date and time." Without unsaved
  changes it is the first sentence alone. User state alone is dropped at close, so a project in a read only
  folder that was only looked at leaves no copy.
- Natively, while a save runs for more than 5 s, as when a network folder
  no longer answers, the banner of a failed write says "Saving is taking
  longer than usual. Your latest changes aren't saved yet. Check that you
  can open the projects folder.", unless it shows why another write or
  storing the user of the install failed. It goes once the save ends or its project is gone, and does not
  count as the warning that a save failed. Closing the window waits for
  that save.
- After the write that kept the copy, the banner the file errors use says
  so once, in the calm style of a notice (the panel's paper and outline,
  not the error red), until it is closed or replaced or another page
  shows. It says "Hinagata upgraded this project. The original is saved as
  backups/<date>.log in the project folder." In the browser it says
  "Hinagata upgraded this project and kept a backup in this browser." Nothing blocks and
  nothing asks. Where the banner sits on the document page is in
  `ux-core.md` section 3.1.
- A `.hinagata` export holds the log as stored and no copies, so an upgraded
  export is refused by an older build as "saved by a newer Hinagata" (section
  2). Export an older copy by hand from `backups/` (it is a `project.log`).
- Debug builds fake the next version step: with
  `CADARA_DEBUG_NEWER_VERSIONS=1` the app counts its Part and Assembly
  modules one version newer (`ModuleRegistry::pretend_newer_version`), so
  every project it opens loads as upgraded. Release builds don't have it.
- Attachments are never migrated. Their bytes are immutable and their BLAKE3
  ids sit in old entries of every branch. A module that reads a file format
  differently later handles that when it decodes the bytes.
- Peers: the sync handshake exchanges the format version and the module
  versions of every module the build can write (`sync.md` section 3). A live
  session needs them equal. The
  older peer is refused with "Update Hinagata to join this session", since it
  cannot read newer entries and nothing writes older ones. Equality is on
  these versions, not the app version, so releases without a format change
  keep working together. Merging an older file offline (`merge_remote`)
  opens and migrates it first, a newer file is refused like on open.
- Entries are never skipped when unknown: every replica must replay the same
  log to the same view.

## 4. Compression

Compression applies to `project.log` itself, so to the projects folder, the
browser records and exports alike, and to `draft.recovery`.

Measured with a throwaway program on a copy of the test project (98 KB), the
same with the drag coalesced (81 KB), and a 1.2 MB log made of 12 copies with
fresh ids and jittered numbers. "cbor" is the same tree in CBOR with UUIDs as
16 raw bytes, standing in for a binary encoding. Native timings, Apple M
series. Wasm cost is the size a release cdylib grows by for one compress plus
decompress call.

| Compressor | Test 98 KB | Big 1.2 MB | Big as cbor | Compress / decompress 1.2 MB | Wasm size |
| --- | --- | --- | --- | --- | --- |
| deflate level 6 (`miniz_oxide`) | 10.0 KB (9.8x) | 127 KB (9.3x) | 100 KB | 5.4 / 0.8 ms | +47 KB, already linked |
| `lz4_flex` | 15.3 KB (6.4x) | 203 KB (5.8x) | 120 KB | 0.4 / 0.1 ms | +14 KB |
| `ruzstd` (only `Fastest` encodes) | 14.1 KB (7.0x) | 193 KB (6.1x) | 149 KB | 3.6 / 1.2 ms | +239 KB |
| `brotli` quality 5 | 8.4 KB (11.7x) | 99 KB (11.8x) | 74 KB | 6.3 / 0.8 ms | +1.15 MB |

- Chosen: deflate level 6 in a zlib stream, through the workspace's deflate
  crate with its pure Rust `miniz_oxide` backend. `zip` already links both
  for export, so the wasm build does not grow. Licenses MIT, Apache-2.0 and
  Zlib, all allowed by `deny.toml`. A 1 MB log costs about 5 ms per autosave
  natively.
- Rejected: brotli compresses 16 to 22% better but adds 1.15 MB to the wasm
  build. `ruzstd` only implements its fastest level and loses to deflate.
  `lz4_flex` is fastest but 50 to 60% larger, and speed is not the
  bottleneck.
- The UUID share needs nothing extra: ids repeat, and deflate already removes
  most of them.
- Binary encoding: later. It saves 20% after compression (127 KB to 100 KB).
  Against it today: the erased deserializers implement only maps
  (`visit_seq` is `todo!()`), non-self-describing formats (bincode, postcard)
  break `skip_serializing_if` and would make migrations keep old Rust types,
  and JSON stays readable while the format still moves. Worth revisiting for
  multi-megabyte files or the network protocol, where a self-describing
  binary (CBOR) keeps the `Value` based migrations. The prefix version allows
  the switch without a break.
- Autosave compresses only the entries the log gained since its last save.
  The body stays one zlib stream over the same JSON: each save ends its
  entries at a byte boundary (a sync flush), and `]}` with the checksum
  follows as a last block of its own, which the next save replaces
  (`GrowingLog`). Every build of format version 2 reads it. The first save
  after opening compresses the whole log anew. Each new piece is read back
  and compared with its entries before the file is written, and a piece that
  differs is replaced by the whole log compressed anew.
- Later, not now: autosave still writes and hashes the whole file. An append
  friendly body (compressed chunks of entries, new entries appended as a
  chunk) avoids that under a new format version.

### Names that nest deeply

The name of a face holds the names of the faces it was made from. A part
whose steps are each built on the last one's end face nests its names one
level deeper with every step, two levels of JSON for each. The file holds
them nested, whatever their depth.

- A reader that recurses into them needs more stack than a browser has, and
  `serde_json` stops at 128 levels, after about 54 such Extrudes. So between
  the file and the app the outermost `parents` of a name that nests more than
  24 levels becomes a text of the JSON it stands for (`project::deep`). That
  text is read, written, copied and moved through migrations without
  recursion. It never reaches a file: writing puts the JSON back in place.
- An edit whose names nest more than 1,000 levels is refused with a message
  before anything is stored, and an open draft stays open. So nothing is
  saved that does not open again. User state counts too, such as a Section on
  such a face, since a live session sends it and would end over it.
- A file reads up to 1,200 levels, since a build makes names from others.
  One that nests deeper, in names or anything else, does not open and says
  so. No build can have made one in practice: a part of 300 such Extrudes
  already takes minutes to build.
- A migration of a module sees a deep `parents` as such a text. One that
  changes names has to change it there as well.

Builds before this read such a file no further than 128 levels of JSON and
say it is not valid. They leave it as it is.

## 5. One stored change per drag

Every drag already previews in session state and undoes as one step:

| Drag | During the drag | Stored |
| --- | --- | --- |
| Manipulator (insert, move body, reference image) | `EditDraft` per frame | in the draft's recorded `edits` |
| Value handles (depth, radius, every `Number`) | `EditDraft` plus `SetExpression` per frame | in the draft's recorded `edits` |
| Typing in a dialog number field | per keystroke, same as above | in the draft's recorded `edits` |
| Sketch point | viewport `drag_preview` | one `MovePoint` batch on release |
| Camera, view cube, rollback bar | viewport or session state | nothing |
| Tree reorder, explorer moves | nothing | one change on drop |

The bloat comes from editing a committed step: `DraftOrigin::Edit` records
every edit, and accepting commits all of them in one entry. Only
`InsertChange::SetPlacement` was coalesced (`is_placement`), so a reference
image drag stored every frame. Recorded edits are right in principle: they
carry only the fields the user touched, so a peer's concurrent edit of
another field survives. Committing a diff against the draft's copy of the
step would revert it.

- Chosen: generalize `is_placement`. `ModelingTransaction::supersedes(&self,
  earlier)` is true when both set the same field of the same step (both
  `ReferenceImage(SetPlacement)`, both `Extrude(SetExtent)`, both
  `SetExpression` of one input, ...). Each operation's change enum says which
  of its variants set a whole field. `Draft::edit` removes a superseded
  earlier edit before appending the new one. Checkpoints hold copies of
  `edits`, so draft undo is unaffected.
- A move of a part, a Move step or a reference image sets only some numbers of
  where it lies, so it replaces an earlier one only when it sets all the numbers of that one.
  Accept then keeps each number in the last move that sets it, and drops a
  number that ends as it was with the expression it had.
- Sketch changes never supersede: drags already store once, and later sketch
  changes can read point positions, so dropping an earlier move could change
  the result. The plane and the offset are the exception, nothing else in the
  sketch reads them: Accept keeps the last change of each, and none when it
  ends as it was.
- Not in `project`: merging persistent entries there would need to know what
  args mean, and accepting a draft is already one entry.
- Rule for new UI: a continuous interaction previews in session state and
  stores one change when it ends.
- In a live session a peer sees others' open drafts, drawn as ghosts
  (`sessions.md` section 4). They go through the unsaved channel (`sync.md`
  section 5): each user's current state, latest wins, never an operation
  log, sent at most ten times a second whatever the monitor refresh. Only
  the accepted draft is a persistent change every peer must get.
- Measured: coalescing the test project's drag saves 17% raw but only 5%
  compressed. It matters for replay time and for the history list more than
  for size.

## 6. PersistentUserData

- Per user it already works: a `UserTransaction` is applied only when the
  user of its entry's session is the viewer. Data is per `DataId`, so the
  modeling module's section is per document.
- First use, in this branch: `PersistentUserData { view: Option<SavedView> }`
  with `SetView(SavedView)`. `SavedView` holds the orbit target, yaw, pitch,
  roll, distance and whether it is orthographic, and the logical size of the
  view it was saved in (`window`, added after the user test build of
  2026-11-30, left out when unknown, and ignored by older builds), and
  whether it was a view cube face view shown orthographic while
  perspective is chosen (`face_view`, added later the same way, left out
  when false). Opening
  a document restores it instead of the iso fit, zoomed out in a view of a
  narrower shape than `window` until it shows as much across, never in
  (`ModelingViewportState::restore_view`). A model landing after the tab
  first drew keeps the restored view.
  In a narrower or shorter view a scene larger than the view stays as it
  shows, any other reaching under a panel, the suggestion bar or out of
  the view is panned into the area the panels and the suggestion bar leave
  free, or framed there when it doesn't fit at that zoom
  (`view_frame::restore_view`). Until the user moves the
  camera or another framing does, leaving the document saves nothing, so
  `window` stays the size the view was chosen in. The
  projection the user chose is saved, not the orthographic view sketch mode
  forces, and in sketch mode the view from before the sketch. A face view
  opens orthographic until the next orbit. An assembly saves its camera per
  user the same way.
- Not in undo: Ctrl+Z must never undo a camera save. A new payload
  `LogPayload::UserState(Vec<Change>)` carries only `UserTransaction`s, the
  resolver keeps it always active and it neither takes undo nor clears redo.
  `Project::apply_user_state(cb)` writes it. A `UserTransaction` inside
  `Changes` stays undoable with the changes around it.
- Written when a document tab is left (switching tabs, closing it, closing
  the app), only if the view changed since the last save
  (`view_frame::save_view`). Without a save yet it is compared with the
  view such a document opens with, the scene framed in perspective, so
  leaving an untouched empty document writes nothing and choosing
  Orthographic in it does. Never per frame:
  each save stays in the history forever. A crash loses the last view.
- `UserState` entries are not edits: `document_edit_times` and the future
  history list skip them.
- Keying: each install has one random user id (section 14.10), and every
  version 2 session is written as that user. Builds before it wrote
  `UserId::local`, the same on every install. A viewer's user state is
  every change written as `local` applied first, then the viewer's own,
  each in key order (plan decision 19, `history-semantics.md` section 8),
  so what older builds saved is a baseline every user inherits and each
  user's own changes act on it.
- A `UserState` entry rides on a session and so on its branch: a view saved
  on a branch is seen on a branch that imports it, not from main before
  that. That is acceptable. A new branch gets what its maker's state on
  the branch it starts from holds beyond the selected point as one
  `UserState` entry after its line in the list (`branches.md` section 4).
  User state of project wide data, the open branch, shows on every branch.
- With the section rework it also holds the sections (several,
  each with its eye) and the steps and parts the user showed or hid, which
  left `.library/state.json` and now travel with the file and the history.
  An assembly keeps its sections, its hidden instances and the parts hidden
  inside placed Assemblies the same way. Each
  toggle and each saved section is one `UserState` entry, written right
  away, except while the copy of section 3 is due: then user state waits
  for the next real change and is written with it. The session keeps the shown state the build reads, filled from the
  user data when the document opens.

## 7. Recovery file

- `draft.recovery` in the project folder next to `project.log` (a second
  record in the browser build). Same prefix, format and module versions and
  compression. Body: `modules` and one entry per open draft, naming the
  branch, document, data and module it was made on and holding the
  serialized `Draft` with `history` and `redo` each capped to the newest 50
  checkpoints (section 14.13). So a draft left open on Main and another in
  the same document on the branch Tall both come back. An open Assembly draft (Insert,
  Move, Joint) is kept and guarded by `draft.opening` like a step draft.
  Numbers typed into an open sketch dialog are kept with their units written
  out, since the document may have others when the draft comes back.
- It exists only while some document of the project has an open draft. It
  holds the open drafts of every branch: those of a branch that isn't open
  stay as they were last written, also when the project's folder is renamed
  or moved, and on open each comes back on its branch. A switch of branches
  whose write fails doesn't happen (`branches.md` section 3), so no draft
  is left unwritten on a branch that isn't open. A draft whose document,
  data or branch is gone is reported and dropped, the others open. Deleting
  a branch drops the drafts kept on it, and one that another window deleted
  comes back when this window has a draft on it (`branches.md` section 2).
  Two windows on one project write one file, so a write keeps the drafts in
  it that this window neither made nor ended. Drafts it read from the file
  stay there also when it deletes their branch, since another window may
  have them open, and the next open reports and drops them. Two tabs of a
  browser each write the file as they know it. The file
  is written on the autosave timing when a draft changes, kept on quit and
  when a tab closes, and loses an entry on that draft's Accept (Finish for
  a sketch) or Cancel (the file goes with the last one). The draft a tab
  keeps for Undo after Cancel (`steps.md`, Undo) is never written, so it
  doesn't come back after a restart or a crash.
- The file holds the drafts of every window that has the project open. A
  window replaces only its own entries (section 12), so another window's
  draft stays when this one accepts or cancels, quits or crashes. Entries
  don't expire: whichever window opens the project next, a week later or
  after a crash, reopens them.
- Two windows may keep a draft of the same part. The one written last
  reopens. The other stays in the file, with its pencil mark in the Projects
  page, and opens the next time the project opens after the first ended.
- On open the draft comes back as session data, never as a log entry, and
  its dialog reopens silently (no notice). Only Accept (Finish for a
  sketch) or Cancel end a draft. A kept draft shows a pencil mark on its
  document in the Projects page, on the collapsed folders that hide it
  (`projects.md`), on its project card and in the tab bar,
  which reads only the entry list of the file.
- `draft.opening` next to it (a record in the browser build) holds a JSON
  array of the `[branch, data]` pairs whose draft preview is guarded, the
  key of a draft here too. Showing a draft
  adds it, and the first frame that drew a build with its preview removes
  it, so building or meshing that crashes the app leaves it named. Opening
  the project never builds drafts: it reopens the named ones with the
  preview off and a note in the dialog status. A changed value, a pick,
  undo, redo or Accept turns the preview back on and removes the note, and
  the id stays named until a build after that is drawn. Cancel and deleting
  the document drop it, renaming the project keeps it.
- Never in the history, never synced, never exported.
- When the project changed since the draft was written (another device, a
  merge): an edit draft is rebuilt by applying its recorded edits to the
  current step, each checkpoint the same way. A sketch that then differs from
  what the draft showed is solved (section 8). A new draft whose insert
  position vanished appends. An edit draft whose step was deleted opens as
  a new step with a warning in its dialog status, and edits or picks that
  no longer apply show their step errors there, never dropped silently.
  Changes arriving in a live session leave an open draft as it is, Accept
  puts it onto the step as it is by then (`sessions.md` section 4).
- A draft that names a parameter also holds the `parameters` in reach (for a part inside an Assembly those of the Assembly too). A
  parameter renamed since, told by its id, takes its new name in the draft,
  its undo steps and its recorded edits, and one deleted since the value it
  had, even if a new parameter took its name. A file written before has
  none and the draft keeps the names it holds.

## 8. Sketches after a merge

A sketch is solved where somebody edits it, and the edit stores the
positions the solve gave (`converged_moves`) as `MovePoint` and
`SetCircleRadius`. Two edits made apart each store positions solved without
the other, and the later one wins per point, so the merged sketch can break a
constraint. Replay marks such a sketch (`Step::merged`, the rule is in
`history-semantics.md` section 16), and the walk solves a marked sketch as it
solves one with projected edges or expressions (`Step::solves_in_walk`): from
the stored positions, into its output, never into the stored sketch.

- The mark follows from the entries each writer had seen, so every peer gets
  it, and a view replayed in full gets the same as one extended entry by
  entry. A log written before entries recorded `seen` gets none and builds as
  it did.
- `merged` is state of the replay alone. No transaction carries it and no
  project file, log or recovery file holds it as true, and it is left out when
  false. A reopened draft takes it from the committed step. It belongs to what the walk builds a step from, so the model cache,
  the walk cache and the web worker build the step anew when it changes.
- The mark stays as long as both edits are in effect. The next edit of the
  sketch starts from the positions shown and stores what its solve gives,
  after which a further solve of the marked sketch moves nothing, bit for
  bit. Undoing one of the two edits takes the mark away, unless a later
  edit was made with it there.
- A solve that finds no positions fails the step and shows why. With
  constraints that contradict each other: "Edits that didn't know of each
  other left this sketch with constraints that contradict each other. Remove a
  constraint or change a value." The other edit was made apart, or an Undo
  took away one the writer had. The open sketch names those constraints
  instead (`sketch.md`). Otherwise: "Edits that didn't know of each other left
  this sketch with no positions that fit its constraints. Move its points
  closer to the shape you want, or change a value." The solve and the search
  for a contradiction both start from the stored positions, so with points far
  from every solution the first text can show for constraints another start
  would solve, and the second one for a contradiction in a sketch so large
  that the search gives up.
- An open sketch is solved as it stood when it opened, and its entry is
  written at Finish, when its writer has every entry in the log. So an edit
  that arrived meanwhile, such as one of another window, leaves no mark.
  Finish applies the draft's edits to the committed step instead. When that
  gives what the draft shows, nothing came in and the edits are written as
  they are. When it differs, the sketch is solved and the moves are written
  with the edits in one entry. When it doesn't solve, nothing is written and
  the sketch stays open with the other edit in it and its undo steps, naming
  the constraints or showing the second text. Finish then works as on any
  over defined sketch. A draft of the recovery file, which goes onto the
  current step when it opens (section 7), is solved there the same way, with
  each of its undo steps. A sketch with projections or expressions is left to
  the walk.

## 9. Library state

- `.library/state.json` in the projects folder holds what belongs to the
  user and not to a project: recents, collection icons and descriptions,
  and settings (Show constraints, Draw variants, Scroll input, Touch-sized
  controls, the Joint intro, the unit of new documents, the printer's size and the
  slicer of 3D print, the format of the last export), the side count of the last
  polygon, when the note about the browser's storage was last answered
  (`web.md`, "Storage the browser may delete"), and the guided lessons (`lessons.md` section 6). It is
  JSON.
- Two windows or browser tabs on one projects folder keep each other's
  changes. A write takes what the file holds by then and changes only what
  its window changed itself: a setting, a detail of one collection, or one
  recents entry (`storage::shared_json`). When both changed the same one, the
  window that writes last wins, except that a recents entry keeps the later
  time it was opened. An entry one window drops stays when the other opened
  it again since. The recents are sorted by that time after such a write.
- Natively the read and the write are one step under a lock on `state.lock`
  beside it, as for the recovery file (section 12). In the browser a tab
  writes from what it knows and joins what another tab had stored in a second
  write a moment later. So a change of another tab is lost only when this one
  did not know it and goes away between the two.
- The Projects page reads the file each time it shows, and in the browser
  also when the tab hides or shows. A setting changed in another window
  applies in this one from its next start.
- A window of a build before 2026-12-23 still writes the file whole.
- A description of Personal is stored like any collection's. Without one,
  or with an empty one, Personal shows its first text ("Your private project
  space.").
- Every field has a default, a missing field takes it, and a top-level
  field this build does not know is kept as it is and written back, so an
  older build never drops what a newer one stored there.
- A field that does not decode (a value a newer build added to an enum, a
  damaged file) takes its default alone: the other fields stay, and a
  recents entry that does not decode drops only itself.
- Whenever anything was dropped the file is renamed to
  `state.unreadable.json` beside it (`state.unreadable-2.json` and on when
  that name is taken, never overwritten) before what could be read is
  written back, and the app says once, at start, that settings were reset
  and, outside the browser, where the file is kept, in the banner the file
  errors use.
- `.library/card.key` holds the 32 random bytes every `card.cache` of the
  root keys its log hash with (section 1). It is a cache key, outside the
  compatibility promise: a missing or damaged key is made anew and every
  card is read again once.

## 10. Leaving the page in the browser

- When the page hides (`visibilitychange` to hidden: another tab, another
  app, a locked phone) or goes away (`pagehide`: a closed tab, a reload, a
  link), the app writes at once what autosave would write after its quiet
  time, a description or tag being typed (`projects.md`, "Descriptions"
  and "Tags") and the camera of the shown document like closing the window
  does.
- Browser storage is `IndexedDB`, which has no synchronous write. The
  writes are issued inside the event, from the app's update that the event
  triggers before the browser goes on, and committed at once
  (`IDBTransaction.commit`), so the browser can keep them after the page is
  gone.
- That is not enough for the log. WebKit (the engine of Safari and every
  browser on iPhone and iPad) drops the writes when the page unloads (seen
  in Playwright's WebKit on macOS, not checked in Safari or on iPhone and
  iPad), Chrome drops a log of more than about 64 KB it has not taken over
  yet (seen in headless Chrome 158 from 100 KB on), and a write may be
  refused or wait for the one before it (section 12). So a page that hides
  or goes away before its log landed also sets the log aside: it puts the
  bytes into `localStorage`, which has them when the call returns, under
  `cadara aside <hash of the bytes> <path of the log>`, and removes them
  once the log landed.
- A log set aside is joined into the project (`merge_remote`) and stored
  with it when a tab opens the project, or when a tab that has it open
  hides or shows. One that holds nothing new is removed, one that does not
  join (a newer Hinagata made it) stays. Until then the Projects page and
  its search show the project without it. The path in its
  name is where storage has the project, so a page that goes away before its
  rename landed, also one that failed and waits for its retry, leaves one
  project under the old name, with the edits. Once a move or a deletion of its
  project landed, it moves along or goes. When the app starts and when a tab
  hides or shows, it looks for logs set aside where their project, known by
  its id, is not any more (`Store::find_aside`). Such a log follows a
  project another tab moved (section 12). For a project deleted meanwhile it
  is stored again, with the notice "“<name>” was deleted while another
  window still had changes to it, so it is back.", which ends in "so it is
  back as “<name> (2)”." where another project has the name by then. A log
  with no change beyond the view (its name ends in `-view`) or that is no
  log is dropped, and one of a newer Hinagata stays for that.
- Seen in headless Chrome 158 (closing and reloading a tab) and Firefox 162
  (closing one) with logs of 50 KB to 4.5 MB, also while another tab had
  stored its own log first. Not checked in Safari. Still lost: a log for
  which `localStorage` has no room, and whatever a browser or system that
  ends the process outright takes with it. The room is about 5 MB for all
  projects together, so of two tabs that close with 3 MB each only one keeps
  its log. A tab whose log finds no room gives up the one it set aside
  before.
- The drafts of the recovery file and an imported image or STEP file still
  being stored are not set aside. A log set aside then names a file that
  never landed, so the project opens with the import step and its file
  missing.
- A page that only hides (another tab, another app, a locked phone) stays
  alive while the writes land: seen with a synthetic hide in headless
  Chromium and WebKit, not checked on a real phone.

## 11. What the compatibility promise covers

A project saved by the user test build of 2026-11-30 (8a68e48ac) or later
opens and builds in every later version, and a pick that may have changed
warns, never moves silently. The file holds changes, not results, so the
promise covers more than the bytes:

- How a change applies: replay runs today's `DataSection::apply` on every
  stored change, the sketch's `Sketch::apply_change` and its cascades
  included. Changing what a stored change does changes saved projects.
- How the walk builds a step from its stored inputs, also the view's mesh
  deflection (`VIEW_DEFLECTION`), at which a Fillet or Chamfer leaving a
  face without triangles fails, and the list of tries a Fillet broken in a
  corner takes (`NUDGES` in `walk/edge_feature.rs`), which decides the
  radius it builds with.
- Solver results: the walk solves a sketch with projections or dimension
  expressions, and one merged from edits made apart (section 8), from its
  stored positions (`Step::solves_in_walk`), and
  `apply` solves a sketch and stores the result when a dimension
  expression turns plain (`SetExpression`, or deleting a parameter with a
  value, `settle_plain_expressions`). Both give the same geometry for
  saved input in every later version and on every platform, each floating
  point number within 1e-6 of its size (within 1e-6 below a size of 1) and
  everything else exactly, so a solver change that moves the
  geometry of a saved project comes with a migration or is refused. From
  modeling version 2 `apply` stores what it settled on in the change and
  replays that (section 13), so only changes written before solve again.
  They solve with the `libm` crate, pinned to one version in `Cargo.toml`,
  so a `libm` update changes how old changes replay and is a format change.
  Until the next edit of a sketch with projections, or of one merged from
  edits made apart, stores its positions, what it shows depends on the solver
  of the build that opens it. Geometry the constraints leave free can then
  land elsewhere in a build with another solver, which is why the promise
  above holds the solver to what it gives today. A merged sketch gives the
  same bits on every platform, one with projected edges, whose positions come
  from the model, is within the 1e-6 above. The bits of merged sketches are
  recorded in `crates/replay-check/tests/data/merged_sketches.txt` and
  checked natively and on the web.
  An assembly solved together (`Joint::together`) closes its loops on every
  build from the stored placements, angles and offsets, so where a loop
  closes is covered as well, also after a part of it changed. The baseline
  `four-bar-together` holds one that has to be solved and that a limit
  stops.
- The teeth of a Gear: `gear_tooth.rs`, `gear_ring.rs` and `gear_rack.rs`
  work the outline out from the
  saved numbers with `libm` and a fixed number of steps, to the same bits
  on every platform (`gear.md`, The tooth). Another curve is another
  choice in the file. Its first tooth points along the X
  `ResolvedFrame::on_plane` gives, the X of a sketch on the same face.
- Topological names: `TopoName`, `NameTag` and the rule numbering names
  among equal parents. A change to how a name is built is a format change
  even when the JSON still parses, since old names then resolve to another
  subshape or to none. Names numbered by fingerprint order tie numbers
  while each gap between them in sorted order is under 1e-6, and a pick of
  one whose subshape no longer matches its stored fingerprint takes the one
  subshape numbered alike that does, warning that it was repaired. A pick of
  a piece of a cut subshape (`SplitPiece`) or of a twin does the same, unless
  its neighbors speak for the named one (`naming.md` section 10). On a loft
  a pick that finds no such match keeps the subshape its number leads to, and
  warns unless that one is clearly the nearest (`naming.md` section 19).
- Repair of lost picks: a pick saved with `RefSelector::Single` is repaired
  to the best candidate however far away it is, with its warning, so a
  saved project builds as it did. One made from modeling version 46 on
  holds its place (`RefSelector::Near`) and is only repaired to what lies
  there (`naming.md` section 10). A saved pick takes the new rule when it
  is picked again or accepted with Looks right, one that is only edited
  around keeps its own. The snaps of a joint do the same from assembly
  version 15 on.
- Whole circles: the pick of a whole circular edge saved without
  `Place::whole_circle` is lost once one of its two neighbors is, as a circle
  resized after the pick and then cut into arcs loses it. A new pick sets the
  flag and is found by the neighbor left (`naming.md` section 10). Picking
  the edge again sets it, and so does Looks right on a whole circle.
- Face normals: a face plane, a face extrude, a joint snap and the axis
  of a Revolve, Coil, Pattern or Angle datum saved without
  `PlaneFrame::oriented`, `Extrude::faces_oriented`, `Snap::oriented` or
  `Axis::oriented` read a flat face's normal from the plane's axis
  turned by the face's orientation, which points into the material on
  revolve caps, mirrored faces and some chamfer faces. A new pick sets
  the flag and reads the normal out of the material. A face extrude
  whose faces change sets `faces_oriented` for every face it holds
  (`ExtrudeChange::SetFacesOriented`). A hole saved with
  `Drill::oriented` on a plane without `PlaneFrame::oriented` takes the
  normal from the face's orientation (`hole.md`). `GeometryKey::Plane`
  keeps the axis formula on every face.
- Holes: a hole saved without a `drill` reads its extent like an Extrude's,
  so Through all goes both ways from its plane. A `drill` goes one way, and
  both with `Drill::both_ways`, which the dialog sets when it opens such an
  old hole, so an edit keeps what it cuts (`hole.md`).
- Snap frames: where the snaps of joints and Aligns lie and which way they
  look (`snap::frame_at`, and for the axis of a round face in an Align the
  end stored in `AlignPick::toward`, or the kernel's own direction without
  one), and the seating rule with its `FIT_TOLERANCE`
  (`OpenEnd::seats`), which saved joints and saved Aligns both read. An
  Align turns by the smallest turn, and within `TURNS_OVER` of half a turn
  about the X direction of To (`align.md`).
- Picking an axis from a face (`BuiltModel::repicked_axis`) sets
  `Axis::oriented`. The face the axis already holds, found by what both
  picks resolve to in the model and not by their names, turns Flip over
  where the two normals are opposite, so the step runs the way it did,
  also when the face was found again under another name. Any other face,
  also another piece of the same split face, starts with Flip off and
  runs out of the material. When the held face is gone, an axis saved
  without the flag keeps the way it ran: its direction is read from the
  pick's stored fingerprint, and Flip turns on where the new face points
  against it. An axis with the flag takes the new face like any other. A
  clicked face that resolves to nothing leaves the axis as it is. An
  edit that leaves the axis alone leaves the flag alone. A build from
  before the flag leaves it out, so on a face whose plane axis points
  in, it runs an axis carrying the flag the other way.
- Placements of an imported file: an Import step saved without
  `Import::placed_as_written` keeps the parts its STEP file mirrors or
  scales as the kernel read them, unmirrored and scaled by the inverse, and
  warns to import the file again. A step saved before loses the bodies that lay
  in another file and warns, as only the picked file is kept. New steps set the
  flag (`attachments-and-step-import.md`).
- Damaged bodies of an imported file, an exception to the promise: a solid of a
  STEP file is left out when it holds a value that is not finite or larger than
  1e11 (lengths in mm), also once its part is scaled, and so is what a
  placement puts beyond such a value together with those around it. One that holds
  such a value itself puts its product at the origin of its parent. This also
  holds for a project saved before, since such a shape can end the app or keep
  it busy for good. The step warns and keeps the other bodies, with their ids and
  those of their faces and edges, by position as by saved names. Bodies without a
  name in the file may get another number in `Part N`. The step fails when nothing
  whole is left. Later steps on a body that was left out fail, as their picks
  never move to another body. The project opens, and the file and all steps stay
  saved.
- The limit of 1e11 (`LARGEST` in `crates/occara/cpp/step.cpp`): above it the
  kernel hangs, crashes or takes all memory on some shapes, and below it lie the
  largest map coordinates in mm, 6.1e10 for an east value with the zone number
  in front. A lower limit takes parts out of saved projects. A higher one gives
  parts back that a file replaced in the meantime saved no names for, and their
  step fails (`import::ImportNames`). So either is a change of the format.
- End planes: a To face extrude saved without `Extrude::ends_on_plane`
  ends flat at the depth its flat End face's plane has on the sketch
  normal through the sketch origin, also under a tilted face, until
  another End face is picked. Picking another End face, or another extent
  and then To face again, sets the flag (`ExtrudeChange::SetEndsOnPlane`)
  and ends it on the plane (`sketch.md`). Clicking the End face it holds
  or accepting it unchanged keeps the flat end, while clearing the End
  face picks All, so a face picked after that, the same one too, sets the
  flag. A build from before the flag ends a step carrying it flat, without
  a sign, and refuses a log holding `SetEndsOnPlane` as not a valid
  project.
- Touching bodies: a step saved without `Create::joins_touching` that adds
  to bodies touching each other can keep the wall between them inside the
  solid, and names the faces and edges there as it did (`steps.md`). A new
  step sets the flag, except one from a draft that a build before the flag
  left in the recovery file, and one from an open edit of such a step whose
  step was deleted meanwhile. It belongs to the step for good: editing the
  step leaves it as it was saved, and only making the step again sets it. A
  saved Pattern keeps its way of copying, and the names it gave, only where
  that gives the same body as copying without the wall, so a copied cut can
  now cut a body it left whole before. A build from before the flag refuses
  the file (modeling version 60).
- Copied cuts: a Pattern copies what the cut removed, and names the faces of a
  copy after it. Only a copy that would end inside the body cuts with the whole
  tool, unless the tool stuck out sideways at the original or would itself end
  inside the body (`steps.md`). So a saved part whose copied holes ended inside
  a curved wall gets holes that go through, and its other copies keep their
  shape and names. A copied cut in a freeform face counts only once the body
  lost all of the copy and nothing else, so a saved part whose copies left
  plugs or lost more gets the right shape. A Pattern also checks the piece
  removed from a freeform face before copying it, since a broken face on
  that piece can break the body at each copy. Where no try passes, the copies
  are cut as before, and the step fails only when the volume of the body can't
  come from them or the body is no longer valid.
- Bodies sharing a face: an Extrude with New body from a flat face or up to
  a side with its own outline, and an Extrude, a Revolve short of a full
  turn or a Loft with New body from a sketch region another body was made
  from, make a body that holds the same face, or the same edges around it,
  as the older one. Saved without `owns_faces` the two keep sharing them,
  so a later step that changes the new body (for a Loft, one that changes
  both) gives it a new id and the next free part number, which names and
  joints of a saved project may point at. Picking New body sets the flag
  (`SetOwnsFaces` of `ExtrudeChange`, `RevolveChange` and `LoftChange`) and
  gives the new body its own copy (`naming.md` section 15). A step accepted
  with New body keeps what it was saved with. A Sweep and a Coil share
  nothing and have no flag.
- To next: `ExtrudeExtent::UpToNext` looks for the body along the profile
  normal first, as every To next saved before Flip took it does, and
  `UpToNextBackward` against it (modeling version 5). Both look the other
  way when the profile meets nothing there, or only partly while all of it
  meets the body the other way. Accept writes the variant of the side the
  extrude landed on, and no build or load changes a saved one.
- Tapers: an Extrude keeps its `taper` while an extent other than Distance
  is chosen, and builds straight. An extent that learns to taper later
  leaves steps saved before it straight, by a flag or a migration.
- Fillet sets: `Fillet::radius` and `Fillet::target` are the first set and
  `Fillet::more_sets` holds the others, left out while there are none, so a
  fillet with one radius saves the bytes it always did. An edge in two sets
  takes the radius of the first.
- A changing fillet radius: `end` of the `Fillet` or of a further set, left
  out while the radius is constant. It holds the radius at the far end of
  the chain and `start` (`ChainEnd`), the end where the set's own radius
  holds: an edge of the chain, a face beside it, whether the chain runs
  from that end along the edge the way the boundary of the face does
  (inside of the face to the left, seen from outside), and the corner
  there. `named` says whether the name of that corner differs from the one
  at the other end in more than a number given by position, which an edit
  can swap, since only then the name tells the ends apart. Which end the
  kernel calls first is never stored.
- Copies of copies: a sketch without `Sketch::settles` places its polygons
  and pattern copies as the builds before it did, which can leave copies of
  copies and polygons on copies behind, until a `SettleCopies` sets the flag.
  With it they are placed in the order they depend on each other, and what is
  placed from itself once for each change that sets it or moves a point or
  radius it is placed from (`sketch-patterns.md` section 1). Nothing takes the
  flag back but Undo. When one window undoes the edit that set it after another
  window made an edit relying on it, that later edit replays without the flag
  and can leave a copy behind, until the next edit that needs the flag sets it
  again.
- Ids of copies: a pattern without `SketchPattern::mixed_ids` derives them
  with `copy_id`, one with it with `mixed_copy_id`, and editing a pattern
  never changes which (`sketch-patterns.md` section 3).
- Chamfer sides: `Chamfer::uneven` holds the second distance or the angle
  (in radians), left out while the chamfer has one distance, so that one
  saves the bytes it always did. `sides` pairs each picked edge with a
  reference to the face its distance lies on, told by its name and never by
  its place in an order, and `flip` turns them all. When both faces beside
  the edge have that name but for a number given by position, the face is
  the one still where it was stored, else for twins (faces a step names
  alike) the flat one whose direction is clearly nearer to the stored one,
  and the step fails when neither is. When the name is gone, the face the
  repair of a pick finds counts if it lies beside the edge, with the
  repair's warning. Of the edges on one chain of tangent edges the first in
  `target` that has a stored side decides, whatever `sides` holds for the
  others, and only when none has one does the app choose. An edge that is
  lost doesn't count. A step with an edge without a side is unfinished: it
  builds with a face the app chooses and warns, and how the app chooses may
  change in any version.
- Corners of a Loft: where two sections of an open loft without a
  centerline face 80 degrees or more apart, a loft saved without
  `follows_turns` joins the corners as the kernel did, which can be the
  wrong ones depending on where each outline starts. A new Loft has the
  flag, which joins the right ones (`sweep-loft.md`). Opening the dialog of
  a saved loft, changing it and accepting it keeps what it was saved with.
  Only a new step gets the flag. Where the sections face less far apart,
  both build the same shape with the same names.
- Flat sides of a Loft: a loft saved without `makes_planes` keeps them as the
  splines the kernel makes, with the fillets, shells and offsets that follow from
  them. A new Loft has the flag, which puts them on planes (`sweep-loft.md`).
  As with `follows_turns`, only a new step gets it, never a saved one through
  its dialog.
- Scale along a guide rail: a sweep saved without
  `SweepGuide::scales_from_profile` measures the rail from the first end of its
  path. Where the path was drawn toward the profile, the profile does not keep
  the size it was drawn with, and the body keeps the size it was saved with. A
  new guide rail has the flag and measures from the profile (`sweep-loft.md`).
  Picking the guide rail again or turning Scale on sets it, any other change in
  the dialog leaves it.
- Region picks: a pick saved without `RegionRef::must_keep_half` takes the
  region at its stored point when no region keeps half of its boundary, and
  warns. A new pick sets the flag and is found by the sides of its walls or
  lost, failing its step with Pick again (`naming.md` section 12). The flag
  belongs to the pick, not the step: editing a step or adding a pick to it
  leaves the picks it holds as they were saved, picking a region again sets it.
  A build from before the flag refuses the file (modeling version 34).
- Redrawn outlines: a pick saved without `RegionRef::whole_sketch` is lost
  when its outline is deleted and another one drawn, as it was. A new pick of
  all a sketch outlines sets the flag and takes the only region drawn instead
  (`naming.md` section 12). Picking the region again sets it.
- The camera of `SavedView`: yaw, pitch and roll turn as `Camera::front`
  does, and `distance` is the perspective distance at a 60 degree
  vertical lens (`camera::SAVED_FOV`), whatever lens the view draws with,
  that shows as much as the orthographic view.
- What a letter and a text may ask of a font (`LETTER` and `TEXT` in
  `crates/sketch-text/src/work.rs`): a lower limit takes letters out of saved
  parts.
- The ids of copies: a copy a pattern of placed parts places is a UUID v5
  of the pattern, its place and the copied part (`copy_id` in
  `assembly-module`), by which hidden copies are saved. An Assembly that
  places one with a pattern saves the id too, in the names of a joint's
  snap, a pattern's axis or a section on a copy's face or edge. A place in
  a hole is the saved form of its `HoleKey`: the name of the hole's wall,
  whose drilled walls all count as the bore's (`section` 0), and, when a
  Hole step drills it at a sketch point, the id of that point, with the
  center in the name set to 0. In a name made from several drilled walls
  the first point counts, and only the walls on that point lose their
  center. A wall the step left unnamed, as in a counterbore saved before
  hole tips, has the key of the named wall on its line. The build that names the copies
  reads the point, `apply` only stores the key. The names of the faces keep
  the place among the centers.
- Patterns of placed parts (`InstancePattern::apply_change`): a switched
  type (`SetKind`) sets only the number of the new type. The pattern keeps
  the count, the count's expression and the axis it has then, whatever the
  change holds for them, and always loses its left out places and the
  expressions of `Spacing` and `Angle`, also when the type stays the same.
  Holes has no count and no axis, so a switch to it drops them and the
  count's expression, and a switch from it takes those the change holds.
  A dialog that wants another axis or count with the switch writes
  `SetAxis` or `SetCount` after it. A value or an expression for a number
  the type lacks changes nothing.
- The turn of a Ball joint (`Joint::angle_deg` and `Joint::swing`): the
  Angle about the joint axis first, then the Tilt off it. Direction 0° leans
  toward the next axis of the second snap's frame in the order X, Y, Z, X,
  90° toward the one after it (`JointAxis::ball_frame`):

  | Joint axis | Direction 0° | Direction 90° |
  | --- | --- | --- |
  | X | +Y | +Z |
  | Y | +Z | +X |
  | Z | +X | +Y |
- Numbers: a value written reads back bit for bit, which `serde_json`
  does only with its `float_roundtrip` feature.
- Materials (section 15): every stored value of the library and its
  meaning, density in kg/m³, colors in linear Rec.709, roughness as the
  perceptual roughness whose square is GGX alpha, and that an `Add` of an
  id the library holds keeps its values. A copied built in material keeps
  its stored values whatever a later build's built in list says. How a
  material draws is outside the promise (`materials.md` section 2).

- Bounds on the work of a replay, below. Entries that come from other
  devices can make small changes multiply, so what a replay does is bounded
  by counts every device agrees on.

### Bounds on the work of a replay

Every bound counts bytes, items or multiplications of what the changes
before it left, never time or memory, so every device stops at the same
place. How many steps a solve takes depends on its values, which are the
same bits on every platform (section 13). A change past a bound is not
refused, it applies less:

| What | Bound | Past it |
|---|---|---|
| Parentheses inside each other in an expression | 256 (`MAX_NESTING`) | the expression has no value, its field says why |
| Text of all expressions of a document after a parameter is renamed, or deleted with its value | 4 MiB (`MAX_REPLACED_TEXT`), or what it was before | the change applies nothing |
| One expression after a parameter is renamed, or deleted with its value | 64 KiB (`MAX_TEXT` in `project`), or what it was before | the change applies nothing |
| One expression written apart from a rename or a deletion it follows | 64 KiB, or what its writer typed | the names it follows read as gone, `w?`, and where that is too long as well, `?` (`history-semantics.md`) |
| Points and curves the patterns of one sketch make | 100,000 (`MAX_COPIES`) | the first pattern past it and those after it make none (`sketch-patterns.md`) |
| Points one computed point of a sketch reads, a polygon on a copy of a polygon on a copy and so on, or radii one radius reads, an offset of an offset and so on | 1,000 (`MAX_READS` in `sketch-solver`) | the point or radius holds still in the solve |
| One solve of a sketch | 10,000,000,000 multiplications (`sketch_solver::MAX_WORK`), counted from the structure of its equations, about a minute on a laptop | the sketch stays as it was (`sketch.md`) |

A solve isn't begun when ten steps of it would pass the bound, so most
sketches too large to solve are told apart at once. One already at rest
needs no solve and is never too large.

Each bound holds for one change or one sketch, not for a whole replay, so
that a change does the same whichever ones came before it. Many heavy
changes still add up: a hundred that each solve a sketch near the bound
take a hundred times as long.

Parameters need no bound: each is worked out once however many others read
it, without recursion.

The heaviest solve of the baselines takes less than a thousandth of its
bound, and no baseline reaches a hundredth of any other. A bound changes
what a stored change does, so moving one raises the module's version, and
comes with a migration that keeps what older changes did.

The bounds came with modeling version 74 and assembly version 22 without
such a migration, as the one exception to the promise above: a project
saved before them opens, and what lies past a bound builds differently
from then on. A pattern of 499 copies of an outline of 101 lines, for
example, makes more than 100,000 points and curves, so its copies are gone
and its step warns. No known project comes near.

Outside the promise: `draft.recovery` (a kept draft that no longer reads
is reported and dropped, the project still opens), `waiting.entries`,
`viewer.state`, `host.state`, `join.state`, `given.state` and
`.library/connection.json` (section 14.16),
`.library/state.json`
(section 9) and session and shared data, which are never saved.

Making a change:

- Additive: a new field with `#[serde(default)]` or as an `Option`, or a
  new enum variant, where the default keeps old changes applying as
  before. It raises the module's `Module::version()` (`FORMAT_VERSION`
  for the container, section 2) without a migration step. Renaming or
  removing a field or a variant breaks old files.
- Anything else comes with a migration (section 3): a container change
  (prefix, compression, body, `LogEntry`, `LogPayload`, `Change`) bumps
  `FORMAT_VERSION` in `crates/project/src/format.rs` and adds its step to
  `FORMAT_STEPS` in `crates/project/src/migration.rs`, a change to a
  module's arguments or to what they mean bumps its `Module::version()` and
  adds its step to `Module::migrate_args`, `migrate_user_args` or
  `migrate_draft`.
- A change of meaning without a version bump keeps every recorded result
  below, or warns with Pick again where a pick may differ.

Tests guarding it, each record changed only with a reason in the commit
message:

- `crates/cadara/tests/baselines.rs`: two projects saved by that build
  (`Drybox`, `Drybox-1`), a hinge project with and without joint limits
  (`tester-b`, `tester-b-limits`), another project with several parts
  (`tester-a`), the example project a fresh library got before the desk
  lamp (`example`) and the desk lamp it gets now (`example-desk-lamp`), a sweep along curves picked one by one out of order,
  closed lofts through three squares and through squares and circles
  (`closed-loft`), lofts tangent to a block, to the sides of another loft and
  between two blocks (`tangent-loft`), a loft with flat sides, rounded and
  hollowed (`flat-loft`), a
  pin seated in its hole and a bushing on the pin by cylinder end snaps
  (`pin-in-hole`), a ball on a stem turning in a tilted socket by sphere center
  snaps (`ball-in-socket`), drilled holes of every type and extent (`holes`),
  a sketch length bound to a parameter that was changed and then deleted
  with its value (`settled-sketch`), the same for a sketch angle
  (`settled-angle`), a tilted side with a fillet after it (`draft`), a
  profile with a hole tapered by a parameter and a tapered face on top
  (`taper`), sketch offsets of a rectangle by
  a parameter, a circle and a slot (`sketch-offset`), offsets of splines and
  an ellipse (`sketch-offset-curves`), a box with a lid (`lid`), bodies on datum
  planes through three points, an edge and a point and along a cylinder
  after the plate under them grew (`datum-planes`), datum axes and points
  that a pattern and a datum plane pick (`datum-axes`), copies of a triangle
  drawn on a copied corner that stayed behind it (`copies-of-copies`),
  lines between copied corners whose copies share an id
  (`shared-copy-ids`), copies of copies that follow and have ids of their
  own, with a fillet on one, a row placed from itself and a drag of the first
  curves after the fillet (`settled-copies`), five assemblies
  whose joints close a loop, three that have to be solved (`four-bar`,
  `slider-crank` and, solved together, `four-bar-together`), one that
  already holds (`door-on-two-hinges`) and one that can't hold
  (`joint-conflict`), a peg aligned into its hole and a block aligned
  to an origin plane (`align`), a text over an arc on its other side and
  one along a spline (`text-on-curves`), a door assembly placed shut and,
  flexible, open in a kitchen that is placed flexible itself
  (`flexible-door`), a part with gears
  on every kind of center (`gears`), ribs along a line, along two joined
  lines and on one side of the sketch's plane with a thickness from a
  parameter (`rib`), an imported plate with faces deleted
  (`delete-face`), moved (`offset-face`), moved
  and turned (`move-face`) or thickened (`thicken`), bent sheets along
  lines with an added corner, along a drawn arc and cut out of a plate
  (`contour-flange`), flanges as a tray on a plate made thinner later,
  flush between reliefs, on another flange, on a bent sheet and on both pieces
  of a split edge with a fillet on the second one, whose first piece was
  dropped later (`flange`), a shelled box with a slot over one edge made a
  sheet, one edge swapped by hand and a flange on its rim (`convert-to-sheet`),
  two imported STEP files with chamfered bodies (`step-import`), one of
  mirrored and scaled parts (`step-import-mirrored`), two imported as
  Assemblies, one placing a mirrored and scaled part (`step-assembly`), an
  Import step whose file was replaced (`step-replaced`), an Assembly whose file
  was (`step-assembly-replaced`), a Part and an Assembly with two
  named views each (`named-views`), an Assembly with three exploded
  views, one with steps whose part was deleted (`exploded-views`),
  drawings of a part with holes and of an assembly (`drawing`), and the
  parts and the Assembly of `pin-in-hole` with comments and a copy of a
  commented part (`comments`), a printed screw and its nut (`thread`), holes
  drilled into round faces (`round-holes`), screw inserts, wood screws, nuts
  and a shaft in their holes (`hole-pockets`), a cut that leaves a gap
  around its tool (`combine-gap`), coils (`coil`), regular polygons in
  sketches (`polygons`), fillets of sketch corners (`sketch-fillets`), a
  lid with a snap fit (`lid-snap`), arms on Ball joints (`ball-arms`), split
  bars with a material each (`body-materials`) and a project two peers
  changed apart and merged (`merged-peers`), all in
  `tests/data/baselines/`, the newer ones saved as format version 2, read
  as Import reads them and build every step of every part (error, warnings,
  bodies, solids, faces, edges, vertices, volume, bounds) and every
  assembly's placements and joint errors and warnings as recorded, hold every
  sheet and view as recorded, and the
  Jar of `tester-a` gives the names it numbers by fingerprint order to the
  subshapes recorded.
- `crates/replay-check/tests/replay.rs`: every baseline replays to the
  saved data recorded natively bit for bit, on every platform and on the
  web under `cargo make test-wasm`, and again with each of its solves
  stored as this build writes it (section 13), as does the copy of
  `settled-sketch` that `upgrade.rs` upgraded. Its `solves` module solves
  a sketch for each constraint added after version 2 to the same bits.
- `crates/replay-check/tests/gear.rs`: the outlines of 40 gears have the
  bits recorded natively on every platform and on the web, and pairs of
  every number of teeth turn through a whole pitch without an overlap and
  with the play asked for. `gear_types.rs` checks 20 rings and 20 racks and
  the gears that run in and on them.
- `crates/sketch-solver/tests/recorded_bits.rs`: solves of every
  constraint kind end on their recorded bits, on every platform and on the
  web under `cargo make test-wasm`.
- `crates/replay-check/tests/upgrade.rs`: a copy of `settled-sketch`
  upgraded on this platform and given new changes that solve writes the
  entries of the copy recorded natively, bit for bit, the old ones
  unchanged but for fields added since at their defaults, and the two
  copies merge into one part in either order.
- `crates/modeling-module/tests/settled.rs`: a change that solves stores
  what the solve settled on, at Accept from the committed step, and replay,
  undo, redo and a reopened copy apply a stored solve without the solver,
  also after another session undoes a change below it, while a change
  without one still solves. A test in `crates/cadara/tests/part_workspace.rs`
  deletes a parameter through the app and finds the stored solve in the
  saved log, and `lost_parameter.rs` beside it deletes one a sketch
  contradicting itself reads.
- `crates/assembly-module/tests/patterns.rs` and `pattern_tool.rs`: the
  ids of copies, what a switched pattern type keeps and drops, also through
  an edit in the dialog, a kept draft and two merges in both orders.
- `crates/cadara/tests/every_change.rs`: a log using every variant of every
  enum the stored changes reach decodes and replays to its recorded state.
  Lines are only added, so a field without a default fails to read it, and
  a new variant fails until `CADARA_RECORD=1` adds a line using it.
- `crates/modeling-module/tests/bounded_expressions.rs`,
  `bounded_copies.rs` and `bounded_solves.rs`,
  `crates/assembly-module/tests/bounded_parameters.rs` and
  `crates/sketch-solver/tests/bounded_work.rs`: each bound holds at its
  number and not before, and leaves the data as described.
- `crates/modeling-module/tests/saved_defaults.rs`: fields added after
  that build and before the every-change log read as recorded when a saved
  change leaves them out.
- `crates/modeling-module/tests/copies_of_copies.rs`: sketches without
  `settles` read, write back and leave their copies behind as before, and the
  first edit that would leave one behind sets the flag once, keeping what
  another window changed in the patterns. Patterns that are placed from
  themselves are built where the sketch stores them, and placed once from there
  when a parameter moves what they are placed from. Patterns without
  `mixed_ids` keep their ids when they are edited, and one id of each kind is
  as recorded.
  `crates/cadara/tests/copies_of_copies.rs` does the same with the project
  `copies-of-copies`, whose picks stay.
- `crates/project/tests/float_round_trip.rs`: numbers read back bit for
  bit.
- `crates/cadara/tests/to_face_saved_before.rs`: a To face extrude up to
  a tilted face saved before `Extrude::ends_on_plane` builds what main
  built at 1c67acd4b (solids, faces, edges, vertices, volume and bounds,
  each number within 1e-6 of its size, and the flat end's corners), until
  another End face is picked.
- `crates/modeling-module/tests/touching_bodies.rs`: a part of two touching
  boxes and a slab across them, saved by main at 1b8a3654a, builds the
  solids, faces, edges and names it built there.
- `crates/modeling-module/tests/new_body_identity.rs`: a New body saved
  before `owns_faces` still becomes another body when a later step changes
  it, and one with it stays the same body, with the names and ids of the
  older bodies unchanged. An Add joining both leaves the faces, volume and
  valid solid it leaves without the flag.
- `crates/modeling-module/tests/loft_turning.rs`: a loft through sections
  facing far apart saved before `follows_turns` builds the volume it did, and
  `crates/cadara/tests/loft_dialog.rs` accepts its dialog without giving it the
  flag, nor `makes_planes`.
- `crates/modeling-module/tests/hole_both_ways.rs`: a hole saved without a
  `drill` keeps its shape and the names of its faces and edges once its dialog
  drills it, and a drill that goes one way keeps its saved form.
- `crates/modeling-module/tests/loft_planes.rs`: a loft saved before
  `makes_planes` keeps its splines and its saved form, and one with it gives
  its faces, edges and corners the same names.
- `crates/modeling-module/tests/sweep_options.rs`: a sweep scaled by a guide
  rail saved before `scales_from_profile` keeps its widths, its volume and its
  saved form. `crates/cadara/tests/sweep_path_picks.rs` accepts its dialog
  without giving it the flag, until the guide rail is picked again.
- `crates/assembly-module/tests/joints.rs`: a joint on such a body placed in
  an Assembly holds after that later step, and fails without the flag.
- `crates/cadara/tests/face_axis_saved_before.rs`: a Pattern and a Revolve
  about the bottom cap of a tube saved before `Axis::oriented` build what
  main built at 53ca3bdc5 (faces, edges, vertices, volume and bounds of
  each body, each number within 1e-6 of its size), also after a click on
  the cap they hold, and keep their direction when another number is
  edited. The Revolve also keeps it after a click on the cap once the
  sketch line under it was deleted and drawn again.
- `crates/cadara/tests/saved_projection.rs`: the chosen projection opens
  again, also from a view nobody moved.
- `crates/cadara/tests/region_pick_saved_before.rs`: an Extrude of a circle
  picked before `RegionRef::must_keep_half`, whose floor's corner radius
  then changes, builds what main built at 53ca3bdc5 (the warning, solids,
  faces, edges, vertices, volume and bounds, each number within 1e-6 of its
  size), also after its step was edited, and beside a new pick that is lost.
- `crates/modeling-module/tests/redrawn_outlines.rs`: a pick saved without
  `RegionRef::whole_sketch` stays lost once its outline is drawn again.
- `crates/modeling-workspace/tests/camera.rs`: a saved view shows as much
  at its target as a 60 degree lens did and saves back alike, a face view
  reopens orthographic as it showed, one
  saved without its window reads and saves back alike, and one opened in a
  narrower window shows as much as it did, a whole scene still whole, and
  saves back as stored. In a smaller window with a left column a close-up
  stays where it was, a whole scene ends in the free area, and a framing
  after the restore saves the view it framed.
- `crates/modeling-module/tests/old_names.rs` and
  `crates/modeling-workspace/tests/twin_selection.rs`: names saved before
  twins had their own still resolve as they did.
- `crates/modeling-module/tests/split_face_names.rs`: parts that extrude the
  pieces of a cut face, saved before those had names of their own, build the
  same shapes, bodies, part numbers and warnings, and their references resolve
  as they did. The picks that led to another piece than the one picked are
  listed with where they lead now, each with the warning.
- `crates/modeling-module/tests/lost_picks.rs`: a pick saved without its
  place still moves to the edge it was repaired to before places were
  stored.
- `crates/modeling-module/tests/resized_circles.rs`: the pick of a round rim
  saved without `Place::whole_circle` stays lost where it was.
- `crates/modeling-module/tests/trim_names.rs`: a trim of a circle saved
  without `SetFromCircle` gives the pieces of the curves crossing it the
  names it gave them before.
- `crates/modeling-module/tests/fragment_order.rs`: rounding noise that
  turns the exact order of mirrored edges around keeps their names and
  picks, and a pick numbered by such noise resolves by its fingerprint and
  warns.
- `crates/project/tests/format_2.rs`: a file of format version 1, also one
  with an empty log and one on another branch, opens with every entry as
  written, the clock of the next entry comes from the log whatever the old
  body stored, the first entry of version 2 names the old heads and records
  the root, a session with a gap is reported once, two copies upgraded
  apart (natively and on the web) hold equal old entries and merge, a
  build of version 1 refuses version 2, fixed ids match the test vectors
  of 14.6, and the fixture `tests/data/format-2/project.cadara` (a fork
  with its line in the branch list, an import back, a copy of a document)
  opens, shows what it was written to show and saves back to the same
  bytes.
- `crates/cadara/tests/format_upgrade.rs`: every baseline that is a
  `.cadara` export of version 1 opens and saves as version 2 with its
  entries and view unchanged and without the open branch and the clock in
  the body.
- `crates/project/tests/clocks.rs`: entries with hostile clocks never use
  up the clocks of a project and end the same in every order, a file with
  no next clock opens and refuses changes, and its copy shows the same and
  takes them. `crates/project/tests/viewer.rs`: what a viewer turns and
  hides is in no entry, and a host takes the first edit after a promotion.
- `crates/project/tests/damaged.rs`: a file with an entry that saw, merged
  or copied itself or a later one is refused as damaged, and
  `crates/cadara/tests/library.rs` lists such a project with that error.
- `crates/project/tests/beside.rs` and `crates/cadara/tests/beside.rs`:
  a child that arrived before its parent joins the log after a restart
  between them, a lost or damaged file lets a resend in, the bounds hold
  against a flood, and a viewer reopens as a viewer with their view.
- `crates/project/tests/bounds.rs`: an entry past a bound on receipt is
  refused from another peer and kept from the project's own file and
  copies, and a build with other versions judges a refused one again.
- `crates/cadara/tests/recovery.rs`: two drafts of one document on two
  branches both come back after a quit, and a recovery file and marker of
  version 1 open on Main.
- `crates/project-info/tests/description.rs`: the first description is
  stored in the two entries of section 17, first descriptions written apart
  lie in one data and show alike whoever merges the other's, every branch
  shows the one written on another, and a build without the module refuses
  the file and a merge and keeps its own project as it was.
  `crates/project-info/tests/tags.rs`: a first description and first tags
  written apart are all kept in every order they are merged in, also after
  the first write is undone.
- `crates/project/tests/history_semantics/`: the tests of
  `history-semantics.md` run each scenario against the real stored form
  and replay as well as against the prototype that states the rules
  (`prototype/mirror.rs`).
- `crates/materials/tests/library.rs` and `projects.rs`: each change of
  section 15 stores in the form shown there and applies as
  `materials.md` section 2 says, a saved library opens the same in another
  project and saves back to the same bytes, peers adding and editing
  materials offline keep each other's work in both delivery orders, a
  copy under a new id and an exported archive keep the library, a built in
  copied by a build with other values keeps the values of the lower key,
  and a registry without the module refuses the file.
- The `materials` baseline (`tests/data/baselines/materials.cadara`, a
  Part and a library with every kind of change and an Undo, written in
  version 2): `replay.rs` records the library like a document's data,
  natively and on the web.

## 12. Two writers of one project

Two windows of the app, or two tabs of the browser app, may hold one
project. Each keeps the log in memory and autosave writes all of it, so a
write checks that it replaces what its window read.

- The revision a window holds is the BLAKE3 hash of the `project.log`
  bytes it last read or wrote, kept in memory only (`storage::fs::Revision`).
  No file gains a byte: `project.log`, `draft.recovery` and the `.hinagata`
  export are stored as before, and an older build opens what this one
  wrote when no upgrade was due. An import makes a new project folder, so
  it has nothing to compare against.
- A write replaces the log only when the stored bytes still hash to that
  revision (`Store::write_guarded` in `storage::fs`). Natively it reads the file,
  compares, keeps the copy of section 3 and renames the new file over it,
  holding a lock on `project.lock` beside the log from the read to the
  rename (`File::try_lock`), so two windows writing in the same moment take
  turns and the second finds the first's log. A write waits at most 200 ms
  for the lock, then fails like any write and autosave tries again. A window
  that closes tries for 3 s before it keeps its changes as a copy (section 3).
  The new
  file is written
  under a temporary name of its own per process and write, and the rename
  is on the disk before the lock is given up. A save runs on a thread of
  its own, and a log it finds in place of the expected one is joined by
  the window once the save ended. Until then the recovery file stays too, so a
  dialog accepted into a change is kept while no log holds the change. On a file
  system without locks the write goes on unlocked and logs a warning, and
  two writes within the few milliseconds between the read and the rename
  can still lose one.
- In the browser a write adds a marker record `replaced <path> <hash>` to
  the `blobs` store in the transaction that stores the log. Adding a key
  that exists aborts the transaction, so of two tabs replacing the same
  content only the first lands, and the transaction is still committed at
  once (section 10). The marker is the last request of the transaction:
  after an explicit commit Firefox (seen in 162) aborts only when the last
  request fails, and stores the rest when an earlier one does. The write
  counts as refused when the error of the transaction or of any request is
  a `ConstraintError`: Firefox names it on the request only, and a browser
  may name it on the transaction only. For the
  same reason a write whose transaction completed counts as failed when one
  of its requests did, such as when storage is full. One write per project
  is in flight, later ones wait for it and store what the tab holds then. After a
  refusal the tab holds its writes until it joined the stored log, and
  while they are held the banner of a failed write stays (when the join or
  the copy failed). When reading the stored log fails, the write is tried
  again like a failed write, meets the marker and reads again. A marker
  is about 100 bytes, one per log write, and nothing removes them yet,
  except a marker whose log is gone: when the stored bytes still hash to
  the write's revision (a project deleted and made again from the same
  file), the write stores again. The read and that write are one transaction,
  so another tab doing the same finds the log this one stored. The check is on
  markers, not on the stored bytes: a log a tab of a build before this one
  stored without a marker is overwritten, and those older tabs still write
  without a check. In Firefox a tab of a build that adds the marker
  first still overwrites what another tab stored.
- A draft is no entry of the log, so with nothing but a draft no write
  would find another log. So a window that lets a project go or closes with
  a draft, open or kept, compares the stored log with its revision
  (`Store::report_replaced`) and goes on as after a held write when it
  differs. In the browser the answer comes later, so a page that closes
  doesn't get it.
- A write that finds another log leaves it as it is. The window reads it and
  joins it into the open project (`merge_remote`), so the edits of both
  windows are kept in one history, writes the joined log at once, and the banner
  says, in the calm style of section 3: "This project was also saved from
  another window. Its changes and yours are both kept." Every join shows
  it, also after the banner of an earlier one was closed. Tabs of documents
  the other window deleted close, as for any document that goes away, and
  the banner says so instead: "Bracket was deleted in another window." Undo
  starts over in the window that joined: a join ends its session
  (`history-semantics.md`), so edits from before it are no longer undone
  there. The window stays on the branch it has open, whichever the other
  window opened, and the next open of the project takes the branch opened
  last. Its branch list shows what both windows created, renamed (the later
  one holds) and deleted (`branches.md` section 2). When the joined log was
  saved at an older version, the write keeps it as the copy of section 3
  first.
- When the window can't read the other log (a newer Hinagata saved it, it is
  damaged or it is another project), or can't take in every entry of it
  (14.11), it keeps its own version as a new
  project `<name> (<YYYY-MM-DD HH-MM>)` beside it (local time, UTC on
  Windows), with the open
  drafts of every branch and what it keeps beside its log, moves its tabs to
  that copy and says: "Another window saved this project in a way this
  Hinagata can't join, so your changes are kept as “<copy>”. <reason>" This
  message stays on every page until it is closed. The original stays as
  the other window wrote it. When the copy can't be
  written, the banner of a failed write says so, the project stays open, also
  after its last tab closed, and autosave tries again to join the log or to
  write the copy, at most 5 s apart.
- A window that closes, or lets go of a project, writes the joined log
  before it goes. A browser tab learns that its write was refused only
  after the write ends, so a tab that goes away right then (a reload, a
  closed tab) sets its log aside for the next one (section 10), and the
  other tab's log stays.

Renaming, moving and deleting a project or a collection in the browser
(`crates/storage/src/fs/browser/folders.rs`). A tab knows only what storage
held when it loaded:

- A move takes what storage holds in the folder by then, read and written
  in one transaction, so it also takes along what another tab saved. Where
  that differs from what the tab held, the tab joins it as above.
- The move leaves a record `moved <project id> <old path>` with the new
  path in the `blobs` store for each project in the folder, and a marker for
  its log at the old place, which refuses the next write of a tab that still
  has the project there. That tab follows the records to the new place,
  joins the log there, moves its tabs, drafts and recents along and says:
  "Another window renamed “<old>” to “<new>”. Its changes and yours are both
  kept." For another collection: "Another window moved “<name>” to the
  collection <collection>." When its copy could not be joined there, only
  the notice of that shows.
- A name may belong to another project by then. A tab compares the id at the
  start of the log it finds, goes on along the records of its project until
  a place holds it, and otherwise treats it as deleted. It never writes to,
  moves or deletes the other project, and lists it from then on. A moved
  collection leaves a record `moved <old path>`, which counts only where the
  new place holds a project the tab knows.
- When another tab already has a folder of the new name, the moved one gets
  the next free number: "Another window already uses the name “<new>”, so
  this is “<new> (2)”." A project created, brought back, imported or kept as
  a copy gets it in the same way: its folder and log are stored in one
  transaction that fails when the folder exists.
- Deleting takes out what storage holds in the folder and leaves the
  markers. When storage has no room for them it deletes without, and adds
  them after. A tab that has the project open learns of it when it hides or
  shows or with its next write. When it has changes it does not know to be
  stored, or a draft open, it stores the project again: "Another window
  deleted “<name>”. It had changes of yours, so it is kept.", or "so it is
  kept as “<name> (2)”." Otherwise its tabs close: "Another window deleted
  “<name>”." A changed camera or section alone brings nothing back.
- A tab whose write meets no marker and finds the folder gone, since a build
  before this one renamed or deleted the project, lists the project again
  and says that it is back (section 10).
- Deleting a collection leaves a project another tab put there that this
  one did not know, and lists it. Deleting a project another tab moved
  leaves it at its new place and says so.
- A creation, move or deletion that fails is tried again before any later
  one of the same place, and looks at the project ids again.
- A record is about 100 bytes, and nothing removes it. A tab of a build
  before this one still moves what it held and writes to the old place.
- A tab learns of a rename in the same way, and only of a project it has
  open, so until then its Projects page shows the old name.
- On the desktop a window whose project another one renamed or deleted does
  not follow it yet: its autosave fails, and closing it keeps a copy.

The recovery file (section 7) is shared by the windows as well:

- It names no window, and its format did not change for this. A window
  knows its entries by their content: a write reads the file, takes out what
  this window wrote or reopened itself, adds the drafts it has open now and
  leaves every other entry (`OpenDrafts` in `crates/storage/src/recovery.rs`).
  Its own entries go last. The file goes when no entry is left.
- Natively the read and the write are one step under a lock on `draft.lock`
  beside it, waited for like the one of the log, so of two windows writing in
  the same moment the second keeps what the first wrote.
- A window that opens a project reopens its drafts, also those another window
  still has open. Such a copy counts as the window's own only once it is
  changed: when the other window accepts or cancels the draft, an unchanged
  copy never writes it back.
- When a window saves at once (it quits, a browser tab hides or shows, the
  desktop app lets the project go), it looks whether the drafts it has open are still in the file
  and puts back those another window took out, by cancelling its copy or, as
  the builds before this one do, by writing the file whole.
- A file this build can't read (damaged, or saved by a newer Hinagata) is
  overwritten once a draft is open, as before, and otherwise stays.
- In the browser a tab writes from what it knows of the file and commits at
  once, since a page that goes away drops a transaction that waits for a
  read. The same transaction reads what it replaced. When that is not what
  the tab knew, another tab had written, and it joins those entries in a
  second write a moment later (`Store::rewrite`). A tab looks at the stored
  file when it shows or hides. So a draft of another tab is lost only when
  that tab wrote it since this one last wrote or looked, this one changes a
  draft and goes away before the second write, and the other tab never saves
  again. In the same way a draft the other tab finished since then can come
  back.
- A window of a build before this one still writes the file whole. While it
  runs beside a window of this build, its last write wins until that window
  saves at once. Such a build reopens only the last of two drafts of one
  part and drops the other when it writes.

Tests: `crates/storage/tests/upgrade.rs` (opening alone writes nothing,
the first upgraded write keeps the old log once and byte equal, the camera
alone leaves an upgraded file, a failed copy blocks the write and its
retries keep one copy, two writers from one file and across an upgrade,
two writers in the same moment, a write that waits briefly for the lock,
kept drafts across an upgrade),
`crates/storage/tests/two_recoveries.rs` (the drafts of two windows in one
recovery file, also written in the same moment, a cancelled copy, two
drafts of one part and a file that does not read),
`crates/cadara/tests/two_windows.rs` (two app windows saving one project,
also when one lets the project go and when only autosave writes, an older
window, or one meeting an entry it can't take in, keeping its edits as a copy
with every open draft and a viewer's role, and sketches open in two windows
reopening after one quit and one crashed), `crates/cadara/tests/going_away.rs`
(the app sets a log aside as its page goes away and takes it in when it opens
or shows the project), `crates/cadara/tests/folders_of_two_windows.rs` (one
window renames, moves or deletes what another has open),
`crates/cadara/tests/closing.rs` (closing the window after
only looking leaves an older file and a read only project, closing with
a blocked save keeps a copy, also of nothing but an open draft, closing
while another window saves keeps none),
`crates/cadara/tests/running_saves.rs` (deleting a project while it
is saved, a save that takes long), `crates/storage/tests/save_on_thread.rs`
(a dialog accepted while another writer's log waits to be joined) and
`crates/storage/tests/browser_store.rs`
(two tabs editing in turn and at the same moment, also over a stale marker, a tab that goes away with
its write refused, what is set aside with little room and for a project that is gone, one tab renaming,
moving or deleting what another edits, also where the name is another project's by then, two tabs
creating one name, a folder change that fails, also when the tab goes away before its retry, a deletion without room for markers, two tabs across an upgrade with the held writes, a project
deleted and made again from the same file, and the open drafts of two tabs,
in a real `IndexedDB`, run by `cargo make test-wasm` in headless Chrome. Only
Firefox fails the first one when the marker is not the last request, so a
change to the writes also runs there).

## 13. Settled sketch positions

Replay gives the same bits on every platform (plan decision 18). Two
changes run the sketch solver when they apply (section 11, Solver
results): `SetExpression` when it settles a plain expression of a sketch
without projections, and `DeleteParameter` with a value for every such
sketch. From modeling version 2 they store what the solve settled on, and
replay applies that without running the solver.

    Before  {"SetExpression":{"step_id":"S1","input":{"Dimension":"D1"},
             "expression":{"text":"30","units":{"length":"Millimeter","angle":"Degree"}}}}
    After   {"SetExpression":{"step_id":"S1","input":{"Dimension":"D1"},
             "expression":{"text":"30","units":{"length":"Millimeter","angle":"Degree"}},
             "settled":{"points":[["P1",-74.76258087236481,47.20669937133685]],"radii":[["C1",6.0]]}}}

    Before  {"DeleteParameter":{"name":"w","value":"(30)"}}
    After   {"DeleteParameter":{"name":"w","value":"(30)",
             "settled":[{"step":"S1","points":[["P1",-74.76258087236481,47.20669937133685]]}]}}

- A point is its id and its settled x and y, a radius the circle's id and
  its value, in the order the solver gives them. Only what the solve moved
  is listed, by the rule `converged_moves` keeps today (more than 1e-12),
  so pattern copies and turned corners, which their sources place, never
  are. `points` and `radii` are left out when empty.
- Replay applies the list as `MovePoint` and `SetCircleRadius` changes,
  with their cascades over patterns, polygons, fillets and offsets, and
  skips a point or circle the sketch no longer holds. A
  `DeleteParameter` list holds every sketch the delete solved, one that
  moved nothing as `{"step":"S2"}`, and `"settled":{}` records a solve
  that moved nothing or did not converge. A sketch the list leaves out was
  not solved when the change was made and moves nothing on replay.
- From modeling version 43 `{"step":"S2","unsolved":true}` in a
  `DeleteParameter` list marks a sketch that does not solve with the
  parameter's value. It keeps the value as its expression, text in place of
  the parameter's name, so the walk goes on solving it and reports that its
  constraints don't solve (`sketch.md` section 3, "Over defined sketches").
  The next change that settles it with constraints that solve stores plain
  numbers. A sketch listed without the mark replays as before, also one
  that did not solve, so an older delete still shows no error.
- `settled` left out means the solver runs on replay as before. Every
  entry written before modeling version 2 is like that and is never
  rewritten (a migration that rewrites old entries could come out
  differently on two copies, which then could not merge). The new build
  leaves it out only where replay does not solve either (another kind of
  step, a sketch with projections, nothing settled) and in a value chosen
  in a review item, which replay solves.
- The writer fills it when the change is made, from the state the change
  applies to: a direct change from the committed data, a change batch in
  order, a draft's edits at Accept from the committed step. Draft edits,
  their checkpoints and the recovery file keep their form until Accept.
- One math library: what replay computes, the solver and the sketch code
  of `modeling-module` placing pattern copies, polygon corners, fillets
  and offsets, takes `atan2`, `hypot`, `sin`, `cos` and `acos` from the
  `libm` crate (Rust, the same code on every platform) instead of the
  operating system's math library (`sketch_solver::math`), and the solver
  adds its products unfused on every platform, where it fused them
  natively and not on the web. `+`, `*`, `/`, `sqrt` and `%` are rounded
  as IEEE 754 says everywhere. `f64::mul_add` is not on these paths: on
  x86_64 without the FMA feature it calls the platform's `fma` (glibc,
  UCRT), which the replay check covers only as far as the baselines reach. Old entries therefore replay
  to the same bits on every platform too, each number within the 1e-6 of
  section 11 of what earlier builds gave on that platform.
- Version: modeling version 2, shared with the additions of section 2,
  since both reach users in one release. A build of section 2 without
  this one would drop `settled` and solve instead, which no release does.
- After an edit of the same sketch made apart, or an undone change below it,
  the stored positions are stale. Replay applies them as they are and marks
  the sketch, and the walk solves it from them (section 8).

## 14. Format version 2: history, branches and fixed ids

Format version 2 is the one project format step of stage B (decision
2.2A, with Duplicate per 2.3A). It stores what a writer had seen, what a
merge, a fork and a duplicate took, the root of fixed ids, data created on
first use, choices on review items, the copy of a document, and the
writer's display name, and it moves the open branch out of the file body
into user state on the project wide branch list. What these fields mean
is `history-semantics.md`. Examples write UUIDs as short names (`P` the
project id, `A`, `B` sessions, `U` a user, `E1` data, `D1` documents,
`T` a branch); the files hold the full lowercase hyphenated form as
everywhere else.

Two choices can never change once files exist: the root of fixed ids is
the project id a session records in the log (14.6), and imports never
replace each other, so a Redo of an import after a later refresh brings
back only what the refresh left (`history-semantics.md` section 4). The
second departs from the owner's draft of 2026-12-18, which says "Redo
restores exactly its original inputs".

### 14.1 The file

The prefix moves to version 2. The body loses `branch` and
`lamport_clock`, everything else stays:

    Before  43 41 44 41 52 41 01 00  {"modules":{...},"uuid":"P","branch":"<nil>","lamport_clock":20,"log":[...]}
    After   43 41 44 41 52 41 02 00  {"modules":{...},"uuid":"P","log":[...]}

The clock of the next entry is one above every clock in the log, read from
the log on load: a stored copy of it could only disagree with the entries.
A version 2 body holding either field reads, and the field is ignored. The
`.hinagata` archive holds this file as `project.log` and is unchanged
otherwise.

### 14.2 Keys and `seen`

A key is written as a pair `[clock, session]`, the clock a JSON integer
and the session its UUID string: `[14,"B"]`. A list of keys (`seen`,
`taken`, `settles`) holds each key once, in key order (clock, then
session id compared as 16 bytes, which is the order of their strings).

Every entry a version 2 build writes has `seen`, after `scope` and before
`payload`:

    Before  {"lamport":14,"session":"B","wall_clock":1797634759038,"scope":"E1","payload":{"Changes":[...]}}
    After   {"lamport":14,"session":"B","wall_clock":1797634759038,"scope":"E1","seen":[[12,"B"],[13,"A"]],"payload":{"Changes":[...]}}

- `seen` holds the heads of the writer's history (`history-semantics.md`
  section 2) and the previous entry of the entry's own session, also when
  a head already reaches it. A single writer writes one pair, its previous
  entry. An entry that follows a received entry writes two, the first
  entry of a resumed session names what arrived while it was parked.
- The clock of an entry is one above the highest clock its `seen` names,
  and 0 when `seen` is empty. A writer needs no other rule: the entry with
  the highest clock of a log is named by no other, so it is always a head.
  A clock therefore repeats what `seen` says, no entry can jump ahead of
  the history it was written on, and every clock of a log holds at least
  one entry. The clocks of version 1 entries stay as they are.
- Every payload carries it: `NewSession`, `Changes`, `UserState`, `Undo`,
  `Redo` and `MergeBranch`.
- The first entry of a new project has `"seen":[]`. An entry without the
  field was written by version 1, and a missing field and an empty list
  differ.
- The first entry a version 2 build writes on a log of version 1 entries
  names the last entry of every old session it holds, once. Later entries
  reach them through it.

### 14.3 `NewSession`

    Before  {"NewSession":{"user":"<nil>","branch":"<nil>"}}
    After   {"NewSession":{"user":"U","branch":"<nil>","root":"P","name":"Robin"}}
    After   {"NewSession":{"user":"U","branch":"T"}}

- `user` is the user id of the install (14.10), never `local` in a version
  2 session.
- `root`, present when the writer's history holds no `NewSession` with a
  `root`: the root a host gave its guest on joining, else the project id
  of the writer's body (`history-semantics.md` section 14). In practice
  once per device that starts on an empty or a version 1 log.
- `name`, the writer's display name when the session started, left out
  when the install has none. A rename shows from the next session on. A
  version 1 session has none and shows as `local` does.
- A session resumed after a branch switch writes no second `NewSession`.

### 14.4 `MergeBranch`, the fork and the forks scope

    Before  {"MergeBranch":{"from":"T","into":"<nil>"}}
    After   {"MergeBranch":{"from":"T","into":"<nil>","taken":[[17,"A"]]}}

- `taken` holds the heads of the source history the review showed. It
  lies inside the history `seen` reaches.
- Creating a branch writes a fork: the first entry of the new branch's
  session after its `NewSession`, a `MergeBranch` from the branch it
  starts at into the new branch, in the forks scope. Forking the open
  branch at its newest point takes the writer's whole history. Forking at
  a past point or from a previewed branch names that branch in `from` and
  the heads of the chosen history row in `taken`, which may lie strictly
  inside `seen`.
- The forks scope is the constant data id
  `3551003a-5643-48de-9d95-0dde7bc94002`, so `scope` keeps its type. No
  tab undoes it, and no data may take that id: a `CreateData` or
  `EnsureData` naming it is invalid (14.11).

      {"lamport":22,"session":"A2","wall_clock":...,"scope":"3551003a-5643-48de-9d95-0dde7bc94002","seen":[[21,"A2"]],"payload":{"MergeBranch":{"from":"<nil>","into":"T","taken":[[20,"A"]]}}}

### 14.5 Data created on first use: `EnsureData`

A new `Change` variant, beside `CreateData`, which keeps its behavior for
random ids:

    {"EnsureData":{"id":"L","module":"<branches>","owner":null,"purpose":"branch list"}}

It creates the data empty and joins its owner once when the data does not
exist, does nothing when it exists with the same module, owner and
purpose, and is reported and applies nothing when the data exists as
other data (`history-semantics.md` section 14). A log can hold several for
one data, also by one writer, who writes it again when the Undo of a merge
could take back the first.

### 14.6 Fixed ids

    id = UUID version 5 (RFC 9562) of the namespace N and the 32 or more bytes
         root (16 bytes) || owner (16 bytes, all zero when there is none) || purpose (UTF-8)

- `N` is `49ace14a-f4be-4fd4-b661-2d8cb1805e50`, made once for CADara.
- `root` is the root of the writer's history: the `root` of the
  `NewSession` with the lowest key that records one, else the root its
  host gave a guest, else the project id of the body
  (`history-semantics.md` section 14). The bytes of a UUID are its 16
  bytes in the order its string writes them.
- Purposes, each tied to one module and one kind of owner:

| Purpose | Module | Owner |
| --- | --- | --- |
| `material library` | Materials `6d8a1de6-4086-42b7-9e56-c53a4175b4f4` | none |
| `branch list` | Branches `ceff8557-a244-47a1-9f61-7e6e0cbfe813` | none |
| `render setup` | Render setup `36946b0c-3443-4d5d-8558-afb3613a8cfa` | the document |
| `annotations` | Annotations `478430b9-8af3-46ec-ae47-3ad0dda856da` | the document |
| `project info` | Project info `f532d60a-0fd6-4fca-99ea-b336a51b1586` (section 17) | none |

- Test vectors, for the root `7e57da7a-0000-4000-8000-000000000001`: the
  branch list is `295306ef-86ca-5e83-803b-fab738ba21d6`, the material
  library `7caba12a-a66e-5875-abf5-edce5b0526df`, the project info
  `b11fe901-0742-50d3-87e1-9c18378dfeef`, and of the document
  `da7a0000-0000-4000-8000-000000000003` the render setup is
  `c909eb62-a941-5d72-8c8b-5cf7662571ba` and the annotations are
  `f6dbcc70-68ff-57bf-b656-2d81983e8a80`.
- A purpose this build does not know is kept, applies like any
  `EnsureData` and is reported once: a later build may know it.

### 14.7 Choices on review items: `Resolve`

A new `Change` variant, written alone in an entry of the field's data
scope:

    {"Resolve":{"kind":"field","id":"E1","target":["Extrude1","depth"],"settles":[[10,"A"],[14,"B"]],"args":{"module":"M","data":{...}}}}

- `kind` is a string, so a later kind still parses. A version 2 build
  writes only `field`, always with `id`, `target` and `args`. Items that
  need no choice are derived and settled by no entry for now.
- `id` is the data holding the field, `target` the field as the module's
  field hook names it (its JSON shape is the module's), `settles` the
  keys of the competing writes the item held, `args` an ordinary
  transaction of the module that writes the kept value. Applying it
  applies `args` to `id`.
- `id`, `target` and `args` are left out when absent. An entry with a kind
  this build does not know is kept, applies nothing and is reported once.
- `args` migrate with the module's `migrate_args`, `target` with its
  `migrate_target`, and both count the module for `modules`.

### 14.8 The copy of a document: `DuplicateDocument`

A new `Change` variant, in the project scope (10.2C, 2.3A):

    {"DuplicateDocument":{"source":"D1","branch":"<nil>","taken":[[14,"B"]],"document":"D2","path":"/Bracket (2)","data":[["E1","E1b"],["S1","S1b"]]}}

- `taken` holds the heads of the writer's history when duplicating,
  `document` and `path` the copy's id and path, `data` a pair
  `[source, copy]` for every data with a random id the source document
  holds, in the order of its data. Data with a fixed id is not listed:
  its copy takes the id fixed for the same purpose with `document` as
  owner (14.6).
- Applying it reads the source on `branch` at the history of `taken`
  (`history-semantics.md` section 9), copies each data under its new id
  with the module's remap of the references to data of the copy, and
  creates the document. It needs no other entry.

### 14.9 The Branches module

A module of the `project` crate, Branches
(`ceff8557-a244-47a1-9f61-7e6e0cbfe813`), at version 2,
registered in every registry. A file names the module once the project has
used branches, so an older build opens a project with only Main as before
and refuses one whose branch list version 2 wrote as saved by a newer
Hinagata. Its data is project wide (`history-semantics.md` section
14): one data per project, the branch list, at the fixed id of `branch
list`, without an owner.

```rust
/// The branches of the project other than Main, keyed by branch id.
/// Main is implicit, named "Main", until a `RenameBranch` names it.
pub struct BranchList {
    lines: BTreeMap<BranchId, BranchLine>,
    /// The branches a deletion named, since version 2. They keep their lines.
    deleted: BTreeSet<BranchId>,
}

pub struct BranchLine {
    pub name: String,
    /// The branch it started from, `None` only for a line naming Main.
    pub parent: Option<BranchId>,
}

/// Version 2 of the persistent args.
pub enum BranchListArgs {
    /// Adds a line, nothing when the branch has one.
    AddBranch { id: BranchId, name: String, parent: BranchId },
    /// Renames a branch with a line, or Main, nothing otherwise.
    RenameBranch { id: BranchId, name: String },
    /// Takes a branch or Main off the list, since version 2.
    DeleteBranch { id: BranchId },
}

/// The branch the user has open, `None` for Main.
pub struct OpenBranch {
    pub branch: Option<BranchId>,
}

/// Version 1 of the user args.
pub enum OpenBranchArgs {
    Open(BranchId),
}
```

    {"AddBranch":{"id":"T","name":"Tall","parent":"<nil>"}}
    {"RenameBranch":{"id":"T","name":"Taller"}}
    {"DeleteBranch":{"id":"T"}}
    {"Open":"T"}

Creating a branch writes, after the fork, one entry in the list's scope:
`EnsureData` of the list when the writer's history lacks it, then
`AddBranch`. Switching writes `Open` as user state. A rename or a deletion
is one entry in the list's scope. The entries of a deleted branch stay in the log, since other branches may
hold them. A branch is gone while one of its deletions had every change made
on it (`Changes`, `Undo`, `Redo` and imports in its sessions) in its
writer's history (`history-semantics.md` section 14). The persistent data
serializes as `{"lines":{"T":{"name":"Tall","parent":"<nil>"}}}`, with
`deleted` only once a branch was deleted, and the user data as
`{"branch":"T"}`. Neither is ever stored.

### 14.10 User ids and display names

- Each install makes one random user id (`UserId::new`) the first time it
  starts and keeps it with its display name in a file of its own outside
  every project: natively `.library/user.json` of the projects folder, in
  the browser its own record of `IndexedDB` under that path, as `{"id":
  "U", "name": "Robin"}`. It is not in `.library/state.json` (section 9),
  which builds from 2026-11-30 to 2026-12-05 save with only the fields
  they know. A version 2 build writes every new session as that user.
- The file holds nothing personal: the id is random and names nobody, and
  the name stays empty until the user gives one (`sessions.md`). The id
  leaves the device only inside the project files and `.hinagata` exports
  the user shares, as intended, since every entry names its writer. It
  links the files one install wrote.
- Deleting the file makes a new user on the next start. The model is
  untouched, and the user state the old sessions saved (cameras, sections,
  shown and hidden steps and parts) stops showing, as it would for another
  user. A file that holds no user, or the all-zero id of `local`, is kept
  as `user.unreadable.json` and replaced the same way, and the app says so
  and names the kept file.
- A new user is stored only while no file is there, in one step against
  other windows (in the browser one transaction), and every window then
  writes as the user the file holds. So two windows that start at once on
  a fresh install are one user.
- Only a missing file makes a new user. A file that does not open (no
  permission, a failing disk) stays as it is.
- Until the user is read or stored, the app tries again like autosave and
  shows a file error, once and never over another one. The model saves meanwhile, in sessions of a new
  random user, never of `local`. User state (cameras, sections, shown and
  hidden steps and parts) shows but is held back from the file, since the
  next start would not know that user again. Once the user is stored, every
  open project writes as it and the state held back is saved as its own.
  The error warns that closing the app loses any view changes still held back.
- User state is resolved per viewer as `history-semantics.md` section 8
  says: every change written as `local` applied first, then the viewer's
  own, each in key order. So a user who upgrades keeps the cameras,
  sections and hidden parts every older build saved as `local`, and two
  installs that merge each keep their own changes on top of that.
- An editor's user state travels with the log like any entry. What a
  viewer of a live session turns, cuts and hides is never an entry of any
  log, so no `seen` can name it: it is kept beside the log (14.16), on the
  viewer's device only (`sessions.md` section 3).

### 14.11 What makes an entry invalid

These rules follow from 14.1 to 14.10 and add nothing to what is stored.
An entry breaking one is refused on receive (`history-semantics.md`
section 3) and reported once on load, where the file still opens and the
entry replays as written, unless it names a later entry (see below). A file
that holds a key twice, which only damage or a hand can make, loads with
the last entry of that key and is reported too. The rules:

- In an entry with `seen`: a clock other than one above the highest clock
  `seen` names, or other than 0 when `seen` is empty (14.2).
- In an entry without `seen`, whose clock follows from nothing else it
  holds: a clock above 2^32. No log has that many entries.
- Any clock above 2^53 (9007199254740992), the last whole number every
  JSON reader keeps exact.
- A key list not in key order or holding a key twice (`seen`, `taken`,
  `settles`).
- In an entry with `seen`: a `MergeBranch` without `taken`.
- In an entry without `seen`: a `taken`, a `root` or a `name`, and a
  `Resolve`, `EnsureData` or `DuplicateDocument`.
- A `CreateData` or `EnsureData` naming the forks scope.
- A `RenameDocument` to an empty name.
- An `EnsureData` of a known purpose with another module or another kind
  of owner (14.6), and an `EnsureData` whose id differs from the id
  derived from its purpose and owner under the root of the entry's
  history: the root its `seen` reaches, else the root a host gave, else
  the body's id. A receiver judges it once that history is in its log, so
  no later arrival of another root changes the outcome. A copy derives its
  fixed ids from the root of the history its `taken` reaches the same
  way.
- A `Resolve` of kind `field` without `id`, `target` or `args`.
- A `DuplicateDocument` whose `data` names a data twice on either side.
- Other content at a key the receiver holds, in its log, aside or
  refused. Content compares as the entry's JSON bytes.
- From another peer only: a text, a number or a `wall_clock` past the bounds
  of `sync.md` section 7. The project's own entries, those of a copy of its
  file and those read back from `waiting.entries` are never refused for it.

An entry waiting aside is kept whole. A receiver that knew only its key
and a hash could neither replay it once its history arrives nor take it
when a peer sends it again, since it would count as held. A refused key is
kept as the key and a hash of the content refused, which is all that
telling a peer "not again" takes. Both are kept over a restart (14.16). What a peer says it holds counts a
waiting entry only while the entry itself is there. A load never refuses
an entry alone: what its own file holds is exposed whole, or the file
does not open.

#### A file whose entries name later ones

Every build gives an entry a clock above everything its project holds, so
what an entry names, in its `seen` or as the `taken` of a merge or of a
copied document, always has a lower key. A log holding an entry that names
itself or a higher key was damaged or edited by hand, and a replay
following such names may never end. The file does not open, with "The
project file is damaged: an entry of its history names a later one.", and
stays as it is on disk. The Projects page lists it like any project it
can't read, and Import refuses such an archive. An entry of version 1
names no other, so no upgraded file is refused for it.

#### Clocks can't be used up by a peer

An entry is exposed only once every entry its `seen` names is, and its
clock is one above theirs. So no single entry moves the clock of a project
by more than one, except an entry without `seen`, which moves it to 2^32
at most. From there 2^53 is as many entries away as no log will hold. An
entry carrying a higher clock names an entry just below it, and waits
aside for one that does not exist, without moving the clock. The rule
judges the entry alone, so every peer refuses the same entries in every
order of arrival.

Considered and left:

- A ceiling for received clocks with room for local writes above it: an
  entry at the ceiling is accepted, and what the user writes next is above
  it, which no other peer takes.
- A limit on how far a clock may jump past what `seen` holds: a jump has
  no use, any limit is a number to defend, and an entry that jumps wins
  over concurrent ones by key order.
- Only the host judging it: two copies of a file joined without a host
  (section 12) have none, and two hosts could judge differently. A host
  judges by the same rule, before it takes an entry.

#### A project with no next clock

Only a damaged file, or one made by hand, holds a clock near 2^53. When
the next entry would be above 2^53 - 16 (one action writes a few entries),
the project takes no more of them (`Project::write_refusal`):

- It opens, shows, measures, sections and exports as ever. Turning,
  cutting and hiding works and is kept beside the log (14.16).
- On open, and again on an edit, Undo or Redo, which change nothing, the
  file banner says "The history of this project is full, so it can't take
  another change. Save a copy of the project to go on working."
- `Save a copy` (`projects.md`) makes a new project under a new id with
  the same history and the clocks numbered from 0 in the order of the
  entries (`Project::editable_copy`). An entry that jumped also names the
  entry its new clock is one above, so the copy holds no invalid clock
  and can be shared. The view of every branch stays the same.

### 14.12 The upgrade from version 1

`FORMAT_STEPS[0]` turns a version 1 body into a version 2 body: it removes
`branch` and `lamport_clock` and rewrites no entry. It is a function of the body alone, so
copies upgraded apart, natively and on the web, hold equal bytes for every
old entry as one build saves them, and still merge. A later build may fill
in module fields added since when it saves, so across builds the old
entries hold equal content, not always equal bytes.

- A body naming a branch other than Main loses it: the project opens on
  Main. No file of a user names another (the app never switched
  branches), and carrying it would need a new log entry, which a pure
  step cannot write. The open branch becomes user state with the first
  switch.
- Every version 1 session starts with its `NewSession` at its lowest clock
  and goes on at consecutive clocks, which receiving relies on
  (`history-semantics.md` section 10). The baselines pass.
- After the step, loading checks every version 1 session for that. A file
  failing it still opens and keeps working on the device, the sessions are
  reported once, and only its sharing is held back, since other peers hold
  the entries after the gap aside.
- An empty log stays empty, and the first entry of the next session is a
  `NewSession` with `"seen":[]` and the body's id as `root`.
- The first version 2 entry names every old session's last entry (14.2)
  and its `NewSession` records the body's id as `root`, since no version 1
  log holds one.
- A `.cadara` archive of version 1 imports through the same step.
- The first write of the upgraded log keeps the version 1 log as a copy
  first (section 3), which a build before version 2 opens.

### 14.13 The recovery file

`draft.recovery` shares the prefix, so its version moves to 2, with no step
of its body. A kept draft is keyed by the branch and the data it was made
on, and gains `branch`, which reads as Main when left out:

    Before  {"modules":{...},"drafts":[{"document":"D1","data":"E1","module":"M","draft":{...}}]}
    After   {"modules":{...},"drafts":[{"branch":"<nil>","document":"D1","data":"E1","module":"M","draft":{...}},
                                       {"branch":"T","document":"D1","data":"E1","module":"M","draft":{...}}]}

`draft.opening` holds the same keys as `[branch, data]` pairs, and a bare
data id, as version 1 wrote, reads as Main by the same rule:

    Before  ["E1"]
    After   [["<nil>","E1"],["T","E1"]]

So the drafts of a recovery file of version 1 come back on Main, where
every draft was made before the app had branches. The field is additive
within version 2: a build of version 2 from before it ignores `branch`.

### 14.14 What an older build shows

Every build from 8a68e48ac on reads the prefix first and refuses version
2 before inflating the body, with "This project was saved by a newer
CADara. Update CADara to open it." (naming Hinagata since the app's rename)
on open and on Import of an archive. It cannot drop the new
fields and save the file without them. It refuses a version 2 recovery
file the same way, so a version 1 backup restored beside a version 2
recovery file opens without its drafts. A live session with an older peer
is refused by the handshake before the first entry (section 3).

### 14.15 Module hooks

Optional per module, each registered with the module, doing nothing for a
module that does not have it:

- the field writes of a transaction: for its args, each field it sets as
  a target and the stored value, and the args that write a chosen value.
  The review derives competing writes from it (`history-semantics.md`
  section 6). Materials (section 15), the Render setup (14.17), the
  Assembly, the Part, also for the material of a body (section 16), and
  Drawings have it.
- the objects a transaction edits, sets, adds, removes and releases,
  whether each exists, the transactions that remove one it set or put back
  one that was released, what it does to a name, the texts with names it
  writes, the next name to try for one that is taken, and the transaction
  once a name or a place in it means something else.
  The repairs read them (`history-semantics.md` section 16). The modeling
  module has them all, the Assembly those of its objects but not yet those
  of names and texts, so no parameter of an Assembly is repaired.
- the parts of its data a solve places together, such as a sketch: what a
  transaction changes that a solve reads or places, which parts it changes in
  the data it applies to, and marking such a part. Replay marks the parts
  that were changed apart (`history-semantics.md` section 16). The modeling
  module has it.
- the histories its args take: for a pin, the branch and the `taken`
  list, which receiving checks against `seen` (`history-semantics.md`
  section 3). No module has it yet (step 36). The module that adds it
  also has to rename those keys where a copy numbers the clocks anew
  (14.11).
- the remap of the references inside its persistent data for a copy, the
  map of `DuplicateDocument`. The Annotations module has it (14.18) and
  Assembly too: a copy's placements and
  its list of inline parts name the copied inline parts. Part has none,
  since a Part names no other data.
- whether its data is project wide. Branches and Project info (section 17)
  have it, a module can never change it once files exist.
- `Module::migrate_target`, the step of a `Resolve` target, beside
  `migrate_args`.

The `modules` header counts the module of every `CreateData`,
`EnsureData`, `Transaction`, `UserTransaction` and `Resolve` `args`.

### 14.16 Beside the log: `waiting.entries` and `viewer.state`

Two files in the project folder (records in the browser build) hold what
belongs to this device and not to the project. Neither is ever sent, put
in a `.hinagata` export or copied to a project under another id. Both have
the prefix, compression and `modules` of `project.log`, so what they hold
migrates with the same steps, and a body `version` of their own, 1:

    waiting.entries  {"version":1,"modules":{...},"uuid":"P","log":[<entry>,...],"refused":[[[14,"B"],"<hash>"],...],"judged_by":{...},"let_go":[[15,"C"],...]}
    viewer.state     {"version":1,"modules":{...},"uuid":"P","user":"U","access":"View","key":["<uuid>","<uuid>"],
                      "log":[{"branch":"<nil>","payload":{"UserState":[...]}},{"branch":null,"payload":{"UserState":[...]}}]}

- `waiting.entries` holds every entry waiting aside whole, as the log
  would, and the refused keys with the hex BLAKE3 hash of the content
  refused, in the order they were refused. When a child arrives before
  its parent and the app restarts, the child is read back, waits on, and
  joins the log when the parent arrives. Reading it back goes through the
  checks of receiving, so an entry the log holds by now is dropped and
  one whose history it holds joins it once it is replayed
  (`history-semantics.md` section 3).
- `judged_by` holds the versions of the format and the modules that refused
  the keys, as `{"format":2,"modules":{...}}`. A build with other versions,
  and one reading a file without it, forgets the refused keys, since it may
  judge them otherwise, and a peer sends their entries again.
- `let_go` holds the keys of the entries a guest let go of (below), left out
  where there are none. Only a peer brings them back, no window or file.
- An entry that crashes its replay stays in the file and is tried once
  more each time the project opens. On the web such a crash ends the page,
  so there the file leaves out the entries that only wait for their
  replay, and a peer sends them again.
- `viewer.state` holds what this copy may write (`Edit`, `View` or
  `{"OwnBranch":"<branch>"}`), the key a host gave a guest to make session
  ids from (`sync.md` section 8, left out where there is none) and
  the user state kept beside the log, by branch, `null` for that of
  project wide data. It exists while the copy is a guest's or keeps such
  state, so a viewer who opens the project offline stays a viewer and
  sees the view they left. State kept for another user than the one of
  the install is dropped. Until the user of the install is read or stored
  (14.10) the file stays as it is, and what it holds shows once that user
  turns out to be its own.
- They are written on the autosave timing after the log, so a crash
  between the writes leaves an entry in both, never in neither, and are
  removed once they would hold nothing. A browser has only queued the
  write of the log by then (section 12), so a tab that goes away in
  between can leave an entry that just joined in neither, and a peer
  sends it again. What a viewer turned before they were raised and is
  just being written to the log has no such copy and can be lost.
- A copy kept of a project whose save is blocked or whose stored log can't
  be joined (sections 3 and 12) keeps the project id, so both files are
  written to its folder too: a viewer's copy stays a viewer's.
- Two windows of one project write the same two files, and the last write
  stays. What the other window held waiting is sent again.
- A file that is missing, damaged, of another project or of a newer
  `version` counts as lost, and the project opens without it. Then the
  entries that waited are no longer held, so what this copy says it holds
  leaves them out and a peer sends them again. A refused key that is lost
  is judged again when it arrives. A lost `viewer.state` loses the
  viewer's own view, and what they then edit offline is refused work on
  reconnect (`sessions.md` section 6).

A log only grows, with one exception: a guest's project lets go of the entries
its host refused, with all that builds on them, once a copy under another id
holds them (`Project::drop_refused`, `sync.md` section 8). The next save writes
the shorter log whole. `waiting.entries` keeps the keys as `let_go`.

A host's device keeps one more file, whom it admitted. The `project` crate
makes and reads it (`Admission::to_bytes`), and it lies in `host.state`
(below):

    {"version":1,"modules":{...},"uuid":"P","participants":{"<participant>":{"user":"U","name":"Alex","access":"Edit","removed":false,"replaced":false,"key":["<uuid>","<uuid>"]}}}

It holds the key of every guest, so it is never sent, exported or copied to
another project. Without it every guest has to ask again. One of a newer
`version` or of another project is not read.

Two more files in the project folder keep the session a project is in
(crate `session`). They hold secrets in plain text, like the rest of the
folder. No export and no `Save a copy` takes them, they are never sent, and
nothing of them reaches the log:

    host.state  {"version":1,"project":"P","user":"U","folder":"<path>","written":7,"generation":"<uuid or null>","session":{...},"admission":"<base64>","codes":{"<participant>":"<request code>"}}
    join.state  {"version":1,"project":"P","service":"<address>","pass":{...},"host":"Alex","host_id":"<public key>","name":"Sam","code":"<request code>","over":"ended","told":{"stored":{"<session>":[[1,9]]},"held":{},"refused":{},"own_only":false},"users":["<user>"]}

- `host.state` lies with whom hosts: the state of `joining` with the code of
  the session, the file of whom it admitted from above, and the request code
  each was admitted with. On end a guarded write leaves an inactive record
  without the code, passes, admission keys or request codes. Removing it
  would let a stale writer replace a missing file. Older lists of retired
  codes and passes marked ended are discarded before opening any rooms.
  An older invitation without its own claim keeps using the session claim
  until replaced.
  A pass also records `removed`. Where missing the project admission
  decides. A replaced participant's pass has both `removed` and an expiry
  `retired_until`. It can learn only of the removal, and only while the
  session runs.
  `user` is the user of the install that hosts, and no other one goes on
  with it. `folder` tells the project from a copy of its folder. `written`
  moves with every write.
  The session's `key` is the secret half of the key pair by which guests know
  this host again (`joining.md` section 5). It stays in the inactive record,
  so the next session of the same install in this folder has it too. A file
  without one, of an older build, gets one when it is read.
  Each pass also keeps the `name` its guest was let in under, which the host
  tells them when they come back. Where missing the project admission says it.
- `generation` is the value of `.library/hosting/<project>.end.bin` when
  hosting starts, absent or null before the first end. End replaces this
  value with a fresh random UUID (16 bytes), even during a project save.
  If a host write can still lose to another tab, End stops the host at
  once but changes the marker only after that write succeeds. On restart
  an inactive record in its original folder finishes a failed marker
  write only while the marker still matches its generation.
  A session held by a stale copy of the folder
  with a different value never resumes. Nothing sends this value.
- One window hosts a project: it holds the lock of
  `.library/hosting/<project>.lock` in the projects root, which the system
  gives back however the app ends. The lock isn't in the project folder,
  which Windows couldn't move then. Where there are no locks, as in a
  browser, and in any case beside them, `host.state` is only written over
  what the window last read or wrote (`Store::write_guarded`). A window that
  finds another file there leaves the session to who wrote it.
  In the browser End checks the saved generation and the revision of
  `host.state` in one transaction before changing the marker. Another tab
  can resume the same generation while the old tab is offline. Both End
  and a write of `host.state` follow moves by the project id. When a project
  is deleted, the transaction removing its host file retires its generation.
  An empty folder at the old name gives no right to change the marker.
  Each write checks its revision and the marker together. The first write
  requires the file to be absent. An older tab can still save its edits to
  the project after another tab ends a session and starts the next one.
- A browser host about to let a guest in or open rooms also checks that
  the successful write was not replaced while its tab slept. The write
  leaves an empty `cadara pending host <hash of host.state>` entry in
  `localStorage` until the revision is replaced, ended or deleted. Only the
  tab that won that write can use the entry. Without it the host retries
  before opening rooms or admitting guests. End checks it too, closing
  silently if ownership is uncertain so guests can try the new host.
  End and project saves do not wait for room in `localStorage`.
- `join.state` lies with a guest: the service the session was joined over
  (`null` on the local network), the pass that brings it back and, once it
  doesn't come back any more, why. `host_id` is the public key of the host the
  copy came from, by which a guest who joins with a code finds the copy to go
  on in. It may be missing, as in files of older builds, until a host with one
  takes the pass. `name` is what the guest called themselves when they were let
  in, under which they go on writing. Without one, as in older files, that is the
  last name they wrote under. `told` is what the host said to have
  stored, to hold aside and to have refused, per session as runs of clocks,
  and whether it spoke of the guest's own entries only. From it the guest
  knows after a restart which changes still wait. It holds no secret. It is
  missing until the host said it and in files of older builds, and one that
  doesn't read counts as missing. It is written at once when it says something
  new of the guest's own entries, else every 10 seconds at most and when the
  connection ends. `users` are the users this device wrote the project as
  while in the session, more than one when the install lost its user. The
  entries of all of them are the guest's own. It may be missing as well, and
  one that doesn't read counts as missing.
- While a removed guest checks its entries, `join.state` holds
  `"checking":true` (absent in older files, then false). Each batch updates
  `told` for the keys it answers. A restart checks the keys again. Once
  finished, `over` is `"removed"` even if the host ended the session during
  the check. Both states make this project view only on opening, even if
  autosave left an older grant in `viewer.state`. The guest keeps the
  receipts so it can recover the same offline work if the shorter log
  didn't reach disk.
- `host.state` stays after `End session`, with the secret key by which guests
  know this host. So whoever gets the whole project folder can pass as the
  host towards them. To give a project away, use `Export project…`, which holds
  none of these files.
- On Unix the app writes `host.state`, `join.state`, `given.state`,
  `viewer.state` and `.library/connection.json` with mode 0600, including the temporary file
  used to replace each one. On reading an older file it tries to remove
  group and other access without adding owner rights. It leaves links and
  files with several names alone. On Windows the files have the rights of
  the projects root, which lies in the user's own folder unless moved.
- The app writes `host.state` and `join.state` whole at once, before what
  they say counts. Nobody gets a pass the host could forget. One that
  doesn't read is reported and kept as it is. The project opens without
  its session, as `Edit` or as whatever `viewer.state` says.

The attachments of this device the project was given (`sync.md` section 4) are
in a file of their own, whoever hosts:

    given.state  {"version":1,"project":"P","files":["<file>"]}

- The project shows every attachment its log names that is on the device, and
  sends and exports only those in `files`.
- Nothing takes a file off the list. Each write joins what is on disk with
  what the window has, so an older window or browser tab removes nothing.
- It is written before the log with the entries that add the files. A write
  that fails holds up nothing else and is tried again. A new project and a
  copy are created with one.
- As a project opens, a file its log names that is on the device and not on
  the list joins it unless another project names it too (`sync.md` section 4).
  So a project of an older app gets its list then, and one whose list is lost
  a new one. This writes the list, never the log.
- The desktop app keeps an empty `given.lock` beside it, which it locks to write
  the list. With that file or a `given.unread.state` a missing list counts as
  lost, not as one there never was. The browser has no such file, as its
  storage loses no single record. A copy made while the list isn't known yet
  gets an empty `given.unread.state`.
- One that doesn't read, of a newer `version` or of another project counts as
  lost. It is kept as `given.unread.state` before a new one takes its place,
  unless one is kept there that doesn't read either. One kept there that reads,
  as after an update, counts beside the list. A read that fails moves nothing.
  None of that stops the project from opening, being exported, copied or
  shared.
- An older app doesn't know the file and gives out every attachment. A folder
  synced with an old list lacks files on it, which are looked at like those of
  an older app.

How sessions connect is a setting of the install, in
`.library/connection.json` of the projects folder:

    {"version":1,"service":"wss://...","relay":{"address":"turn:...","user":"...","password":"..."},"local_network":true}

- `service` is missing while the user keeps the one of the build, so a later
  build can name another one, and empty when they want none. `relay` is
  missing without one. On the desktop the password lies there in plain text.
- In a browser the relay has a boolean `password_required` in place of
  `password`. A true value pauses new connections until the user enters
  the password again in that tab, explicitly chooses to use a relay
  without a password or removes the relay. The replacement is one write.
  The settings writer leaves out the password. The browser checks this
  record on each load and Save in IndexedDB version 2 (`web.md`).
  An address that carried credentials becomes empty with `password_required`
  true. This remains a blocked relay until explicitly repaired or removed.
  Neither format belongs to a project, its recovery file or an export.
- Without a file the app uses the settings of the build. If the file
  can't be read, contains an unknown field in version 1 or gives an
  invalid address, the app uses no signaling service
  or relay from these settings and leaves local discovery off. The next
  save replaces the file. Clearing a service keeps `service` empty even
  when the current build has none, so a later build won't turn it back on.

A hostile peer can send entries that wait forever, so both lists are
bounded, in memory and in the file:

- The entries waiting aside take at most 16 MiB together, counted as their
  JSON. Above that those with the highest keys are dropped until the rest
  fits. An exchange sends entries in key order, so what is dropped is what
  is needed last, and a dropped entry is not held: a peer sends it again.
  Nothing is refused for its size, and an entry whose history is in the
  log waits at most for its replay (`history-semantics.md` section 3), so
  the bound can delay an entry and never lose it.
- The newest 10000 refused keys are kept. An older one is judged again
  should it arrive again.

### 14.17 The Render setup module

A module of the `render-setup` crate, Render setup
(`36946b0c-3443-4d5d-8558-afb3613a8cfa`), at version 1, registered in
`modules::registry`. Its data holds the named views of one document
(`named-views.md`), at the fixed id of `render setup` with the document as
owner (14.6), and is never a document's primary data. A version 2 build
writes it only when a user saves the first view of a document: opening,
reading and recalling write none.

The first save writes two entries. The first, scoped to the render setup
data, creates it, and no tab's Undo reaches it. The second, scoped to the
tab's data (the document's primary data), adds the view, so Undo of the
save removes the view and keeps the data:

    {"lamport":31,"session":"A","wall_clock":...,"scope":"R1","seen":[[30,"A"]],"payload":{"Changes":[{"EnsureData":{"id":"R1","module":"36946b0c-3443-4d5d-8558-afb3613a8cfa","owner":"D1","purpose":"render setup"}}]}}
    {"lamport":32,"session":"A","wall_clock":...,"scope":"E1","seen":[[31,"A"]],"payload":{"Changes":[{"Transaction":{"id":"R1","args":{"module":"36946b0c-3443-4d5d-8558-afb3613a8cfa","data":{"AddView":{...}}}}}]}}

Later saves write only the second entry. Update, rename and delete are each
one entry in the tab's scope. The transaction args, version 1:

    {"AddView":{"view":{"id":"V1","name":"View 1","content":{"camera":{"target":[20.0,12.5,5.0],"yaw":0.785,"pitch":0.615,"roll":0.0,"distance":96.0,"orthographic":false,"window":[1440.0,900.0]},"lens":0.61086524,"frame":[292.0,64.0,1148.0,776.0],"shown":{"module":"04d338d9-b7a9-4f5a-b04d-724466f4058f","version":2,"state":{"hidden_parts":[],"sections":[{"eye":[0.0,0.0,50.0],"flip":false,"id":"S1","name":"Section 1","offset":2.5,"plane":{"World":"XY"},"shown":true}],"step_visibility":{"T2":false}}}}},"number":1}}
    {"SetContent":{"id":"V1","content":{...}}}
    {"Rename":{"id":"V1","name":"Front assembly"}}
    {"Delete":"V1"}
    {"Restore":{"id":"V1","field":{"Content":{...}}}}
    {"Restore":{"id":"V1","field":{"Name":"Front assembly"}}}

- `camera` is a `SavedView` as the user data stores it (section 6 and the
  camera convention of section 11), its `window` always set, `face_view`
  left out when false. `lens` is radians, vertical. `frame` is the
  free area at save time, `[x, y, width, height]` in logical pixels of
  `window`, left out when the whole view was free. `aim` is where the
  point the camera looks at showed, `[x, y]` in the same pixels, left out
  when that was the center of `frame`.
- No number in `camera`, `lens`, `frame`, `aim` or `state` is written unless
  it is finite. A `null` in `camera`, `lens`, `frame` or `aim` still reads,
  and an `AddView` or `SetContent` holding one does nothing but raise
  `last_number`.
- `shown` is written and read only by the module of the document's
  primary data, `module` and `version` naming it. Its `state` is that
  module's JSON with object keys sorted: for a Part
  `step_visibility`, `hidden_parts` and `sections` as
  `PersistentUserData` stores them (the sections that cut, at most six),
  for an Assembly `{"exploded":{"amount":600,"explosion":"E1"},"hidden":["I1"],"sections":[...]}`,
  `exploded` left out while the parts show together and `amount` running
  from 1 to 1000, all steps in full. A recall migrates `state` with the
  module's own step from `version` and refuses a newer one.
- `number` is the N of the default name "View N" the save took. Applying
  `AddView` raises the data's `last_number` to it and adds nothing when a
  view has the id. `SetContent` and `Rename` of a missing view, and a
  `Rename` to an empty or blank name, do nothing. `Delete` keeps
  `last_number`. `SetContent` and `Rename` of a deleted view change what it
  holds and leave it deleted. `Restore` brings it back with the content or
  name it carries, and only a choice (`Resolve`) carries it.
- The field hook names `[V1,"content"]` and `[V1,"name"]`: `SetContent`
  and `Rename` write them, a `Delete` writes both with `null`, so two
  updates, two renames, and a delete beside an update or a rename the
  deleting writer had not seen show in the review, while a rename beside
  an update does not. A choice of `null` writes `Delete`. A choice of a
  content or a name writes `Restore` when the view is deleted where the
  choice is made, else `SetContent` or `Rename`.
- A copy of the document (14.8) takes the render setup at the fixed id
  for the copy, with the same views.
- A build that does not know the module refuses the file on open and on
  Import with "This project was saved by a newer Hinagata. Update Hinagata to
  open it.", as for every module (`ModuleRegistry::check_versions`), and so
  never saves
  it without the views. Builds before format version 2 refuse it as 14.14
  says.

The persistent data serializes as `{"views":[{"id":"V1","name":"View 1","content":{...}}],"last_number":1}`
with the deleted views in `views` too and their ids in `"deleted":["V1"]`
once there are any, and is never stored.

### 14.18 The Annotations module

A module of the `annotations` crate, Annotations
(`478430b9-8af3-46ec-ae47-3ad0dda856da`), at version 1, registered in
`modules::registry`. Its data holds the comments of one document
(`comments.md`), at the fixed id of `annotations` with the document as
owner (14.6), and is never a document's primary data. It is written only
when a user writes the first comment of a document.

The first comment writes two entries, the first creating the data, the
second adding the thread. Both, and every later change, are scoped to the
annotations data, so no tab's Undo reaches a comment and none clears a
tab's Redo:

    {"lamport":31,"session":"A","wall_clock":...,"scope":"N1","seen":[[30,"A"]],"payload":{"Changes":[{"EnsureData":{"id":"N1","module":"478430b9-8af3-46ec-ae47-3ad0dda856da","owner":"D1","purpose":"annotations"}}]}}
    {"lamport":32,"session":"A","wall_clock":...,"scope":"N1","seen":[[31,"A"]],"payload":{"Changes":[{"Transaction":{"id":"N1","args":{"module":"478430b9-8af3-46ec-ae47-3ad0dda856da","data":{"AddThread":{...}}}}}]}}

The transaction args, version 1:

    {"AddThread":{"thread":"T1","pin":{"data":"E1","on":{"Item":{"on":{...},"at":[10.0,12.0,30.0]}}},"comment":{"id":"C1","by":"U1","at":1798000000000,"text":"Too thin for an M6 screw"}}}
    {"Answer":{"thread":"T1","comment":{"id":"C2","by":"U2","at":1798000060000,"text":"8 mm now"}}}
    {"EditText":{"thread":"T1","comment":"C2","text":"10 mm now"}}
    {"DeleteComment":{"thread":"T1","comment":"C2"}}
    {"SetPin":{"thread":"T1","pin":{"data":"E1","on":"Whole"}}}
    {"Resolve":{"thread":"T1","settles":["C1","C2"]}}
    {"Reopen":{"thread":"T1"}}

- `data` of a pin is the Part, Assembly or inline part it is about. `on` is
  `"Whole"`, `{"Placement":"I1"}` for a placed part, or `Item`: `on` a
  `TopoRef` as a step's pick stores it, `at` the clicked point in
  millimeters in the frame of its part, and `instance` the placed part it
  is on, left out for a part's own.
- For a part inside a placed assembly `instance` is the outermost
  placement, the one in the assembly the pin is about. Each further one is
  an `Inserted` level around `on.name` and around every name in
  `on.adjacency`, the one closest to the part innermost. `at`, the
  fingerprint, `numbered` and `holes` are in the frame of the innermost
  part, never in that of a placed assembly. Table places Gearbox as `I1`,
  Gearbox places Leg as `I2` at x = 30, and the pin sits 5 mm from Leg's own
  origin, at x = 35 in Gearbox:

      {"Item":{"instance":"I1","on":{"name":{"step":"I2","kind":"Face","tag":"Inserted","parents":[{"step":"E1","kind":"Face","tag":{"ExtrudeCap":{...}},"parents":[]}]},"selector":...,"fingerprint":{"centroid":[5.0,5.0,40.0],...},"adjacency":[{"step":"I2","kind":"Edge","tag":"Inserted","parents":[{"step":"E1",...}]},...]},"at":[5.0,5.0,40.0]}}
- `numbered` of an `Item` tells which faces or edges had a name an edit can
  swap with its own: all whose names are equal after
  `TopoName::unnumbered`, itself among them. It is left out when no other
  is.
  - `unnumbered` sets to 0 the hole's place among the centers in `HoleWall`
    and `HoleFloor` and the `index` of `FaceExtrudeSide`,
    `FaceExtrudeCapEdge`, `FaceExtrudeSpineEdge`, `FaceAmong`,
    `EdgeBetween` and `VertexOf`. In `ExtrudeSide` and `ExtrudeCapEdge`
    every fragment of a sketch curve becomes the whole curve. A
    `SplitPiece` or `Twin` becomes the name it was made from. The same
    happens in the parents, which are then sorted.
  - Everything else stays: copies of a pattern, turns of a coil, sections of
    a loft, faces of an imported body or of a lid, and curve fragments in every other
    name.
  - It holds a list of `[x, y, z]`, the centroids in millimeters in the
    frame of the part, each face or edge once, sorted by its first name in
    the order of `TopoName`, with all digits and not rounded. Above 300 of
    them it holds only their number, as in `"numbered":412`.
- `holes` is the same list for the first `HoleWall` or `HoleFloor` among the
  parents of its name and theirs (`TopoName::hole`), so for the rim of a
  hole or a fillet on it the middles of the walls, for an edge on the
  shoulder of a counterbore those of the shoulders. It is left out for a
  name without one and for the wall or floor itself and its pieces.
- `copies` holds how many copies each pattern made that the name has a
  `PatternInstance` of, without the original, in the order of
  `TopoName::copies`: its own pattern first, then those of its parents. A
  copy in a grid, a pattern of a pattern, has two. It is the highest number
  a copy has in the model, so copies that landed nowhere at the end don't
  count. It is left out without a pattern.
- A build that reads a pin compares it with what these functions give then,
  so a change of `unnumbered`, `hole`, `copies` or of the order of names is
  a format change (`crates/modeling-module/tests/unnumbered.rs`).
- `by` is the writer's user id (14.10), `at` milliseconds since 1970 by the
  writer's clock. The order of threads and comments is the order of the
  log, never `at`.
- `AddThread` with the id of a thread there is and `Answer` with the id of
  a comment of its thread do nothing, as does any change of a thread or
  comment that is not there. `EditText` sets `edited`. `DeleteComment`
  empties the text and sets `deleted`, and no later edit brings the text
  back.
- `Resolve` adds `settles` to the comments settled before, `Reopen` drops
  them. A thread is resolved while every comment not deleted is settled.
- A change with a blank text or a number that is not finite is never
  written, and does nothing when it is read.
- The module has no field hook, so of two changes of one text or one pin
  the later in the log wins and the review shows nothing.
- A copy of the document (14.8) takes the data at the fixed id for the
  copy, each pin's `data` replaced by its copy where the document holds it.
- A build that does not know the module refuses the file as 14.17 says.

The persistent data serializes as `{"threads":[{"id":"T1","pin":{...},"comments":[{...}],"resolved":["C1","C2"]}]}`
with `resolved` left out while no Resolve holds, `edited` and `deleted`
left out when false, and is never stored.

## 15. The Materials module

The module of the material library (`materials.md`), crate `materials`,
id `6d8a1de6-4086-42b7-9e56-c53a4175b4f4` (14.6), version 1, registered
in `modules::registry` with its field writes (14.15). It writes nothing
until a material is used: a project without materials stores no entry,
no data and no module of it, and opening one writes nothing.

The first use creates the library at its fixed id (14.5, 14.6) in the
entry that adds the material, in the library's own scope:

    Before  {"modules":{"04d338d9-b7a9-4f5a-b04d-724466f4058f":2},...}
    After   {"modules":{"04d338d9-b7a9-4f5a-b04d-724466f4058f":2,"6d8a1de6-4086-42b7-9e56-c53a4175b4f4":1},...}

    {"lamport":5,"session":"A","wall_clock":...,"scope":"L","seen":[[4,"A"]],"payload":{"Changes":[
      {"EnsureData":{"id":"L","module":"6d8a1de6-4086-42b7-9e56-c53a4175b4f4","owner":null,"purpose":"material library"}},
      {"Transaction":{"id":"L","args":{"module":"6d8a1de6-4086-42b7-9e56-c53a4175b4f4","data":{"Add":{...}}}}}]}}

`L` is the fixed id of `material library` under the root, for the root
`7e57da7a-0000-4000-8000-000000000001` the test vector
`7caba12a-a66e-5875-abf5-edce5b0526df`. Later uses and new materials are
an `Add` alone in the library's scope. Edits and deletes are transactions
on `L` in the scope of the data of the tab they were made in.

The persistent args, version 1, one change of each kind (`P` the built in
PLA, `0bde1447-db36-4322-9228-e4c800b784d9`, `M` a material of the
project's own):

    {"Add":{"id":"P","name":"PLA","density":1240.0,"look":{"base_color":[0.791,0.761,0.687],"base_metalness":0.0,"specular_roughness":0.45}}}
    {"Add":{"id":"M","name":"Blue PLA","look":{"base_color":[0.8,0.8,0.8],"base_metalness":0.0,"specular_roughness":0.3}}}
    {"Edit":{"id":"P","change":{"SetName":"PLA white"}}}
    {"Edit":{"id":"P","change":{"SetDensity":1250.0}}}
    {"Edit":{"id":"P","change":{"SetDensity":null}}}
    {"Edit":{"id":"P","change":{"SetBaseColor":[0.5,0.25,0.125]}}}
    {"Edit":{"id":"P","change":{"SetBaseMetalness":1.0}}}
    {"Edit":{"id":"P","change":{"SetSpecularRoughness":0.2}}}
    {"Delete":"P"}

A material without a density leaves `density` out, one not deleted leaves
`deleted` out, and a reader gives a missing `look` field its default
(`materials.md` section 2). The persistent data is the library, never
stored itself, `{"materials":[{"id":"P","name":"PLA","density":1250.0,"look":{...},"deleted":true}]}`.
User, session and shared data hold nothing, `null`, with `()` args, and
no build writes them.

A field write (14.15) of an `Edit` names `["P","density"]` with the stored
value, `1250.0`. A `Resolve` of it writes an `Edit` as its `args`:

    {"Resolve":{"kind":"field","id":"L","target":["P","density"],"settles":[[9,"A"],[9,"B"]],"args":{"module":"6d8a1de6-4086-42b7-9e56-c53a4175b4f4","data":{"Edit":{"id":"P","change":{"SetDensity":1240.0}}}}}}

What an older build does with a project holding the library:

- A build of format version 1 refuses the file by its prefix before
  reading the body (14.14).
- A build of format version 2 without the module refuses it on open and
  on Import with "This project was saved by a newer Hinagata. Update Hinagata
  to open it.", since the `modules` header names the module
  (`ModuleRegistry::check_versions`). It never opens the project, so it
  can not save it without the library. Merging such a file (`merge_remote`)
  refuses it the same way.

## 16. The material of a body

A Part stores the material of each of its bodies (`materials.md` section
2) in a field of the modeling module's persistent data, written by a new
transaction. Both are additive and raise the modeling module's version by
one, from 14 to 15, without a migration step: an older file reads with no
assignments, and an older build refuses a file of version 15 with
"This project was saved by a newer Hinagata. Update Hinagata to open it."
instead of opening it and saving it without them.

The transaction, `B` a `BodyId` (the step that made the body, the
smallest name among its faces then or `null`, and an index), `P` a
material's id:

    {"SetBodyMaterial":{"id":{"step":"S","seed":{...},"index":0},"material":"P"}}
    {"SetBodyMaterial":{"id":{"step":"S","seed":{...},"index":0},"material":null}}

`null` is no material on purpose, which stops the body from following the
body it came from (`materials.md` section 3, rule 2). The Material dialog
writes one per body, all of one Accept in one entry, and a Delete of a
material writes one per stored assignment naming it, in the entry of the
`Delete`, in the scope of the tab it was made in. A Part's undo history
takes an assignment back like any change of that Part.

The persistent data holds the assignments in the order first written,
one per body id, a later write replacing the material in place:

    "body_materials":[[B1,"P"],[B2,null]]

A Part without assignments leaves the field out and so writes the same
bytes as before it. No build reads the field: the walk, the mesh and every
cached build compare the Part without it (`DataSection::part_eq`), so an
assignment rebuilds nothing.

A field write (14.15) of a `SetBodyMaterial` names `["body_material", B]`
with the stored material, `"P"` or `null`, and no value for a body
without an entry. Two peers setting one body without having seen each other end with
the higher key's material and one review item. A `Resolve` of it writes a
`SetBodyMaterial` as its `args`.

### Dropping what a body was given

Setting a name or a material always leaves an entry, so neither goes back to
the state before the first one. Version 78 of the modeling module adds the
transaction that does:

    {"ClearBody":{"id":B,"entry":"Name"}}
    {"ClearBody":{"id":B,"entry":"Material"}}

It removes the entry stored under exactly `B` and does nothing without one.
A body without a name shows its default name. One without a material follows
the body it came from (`materials.md` section 3, rule 2), which a material
of `null` stops. Only taking back a change of an assistant writes it. The
persistent data gets no field, so what an older file holds reads unchanged
and needs no migration step. An older build refuses a file of version 78 with
"This project was saved by a newer Hinagata. Update Hinagata to open it.",
also when it holds no `ClearBody`, as with every version.

A field write of the material entry names `["body_material", B]` with the
value `"cleared"`, so it competes with a material another peer sets, and a
`Resolve` to it writes a `ClearBody`. A name has no field write, dropped or
given.

## 17. What a project says about itself

- The description and tags of a project (`projects.md` "Descriptions" and
  "Tags") are saved data like a document's: one data of the module Project
  info (`crates/project-info`, `f532d60a-0fd6-4fca-99ea-b336a51b1586`) that
  belongs to no document, at the fixed id of `project info` (14.6). Its
  changes are `SetDescription(String)`, `AddTag(String)` and
  `RemoveTag(String)`, its state `ProjectInfo { description, tags }`. So it
  travels with the log through export, import, copies and sync. An export
  holds the whole history, a description or tag that was changed or removed
  included.
- It is project wide (`history-semantics.md` section 14): every branch shows
  the same description and tags.
- The first description or tag writes two entries, never opening a project
  does, so a project without either stays as it was saved. The first creates
  the data in its own scope, which nothing undoes, the second makes the
  change in the project's scope, which Undo on the project page takes back:

      {...,"scope":"I","payload":{"Changes":[{"EnsureData":{"id":"I","module":"f532d60a-0fd6-4fca-99ea-b336a51b1586","owner":null,"purpose":"project info"}}]}}
      {...,"payload":{"Changes":[{"Transaction":{"id":"I","args":{"module":"f532d60a-0fd6-4fca-99ea-b336a51b1586","data":{"AddTag":"3D printing"}}}}]}}

- Tags are a set of texts compared exactly, so two users adding tags at the
  same time keep all of them. That `PLA` and `pla` are one tag is decided
  where they are written and shown, never while the log is replayed.
- Two users who each write first, apart, write into the same data, whatever
  the order their entries arrive in, so a description of one and the tags of
  both all show. Of two descriptions the one with the higher key shows, and
  no review item opens (project wide data gets none). Undoing the first
  write of one of them keeps what the other wrote.
- A build of format version 1 refuses such a project by its prefix. A build
  of version 2 without the module refuses it on open and on Import with "This
  project was saved by a newer Hinagata. Update Hinagata to open it.", since the
  `modules` header names the module, and leaves the file untouched. It never gets as
  far as the unknown purpose, which it would keep (14.6). A project without a
  description or tags opens there as before.
- Later facts about a project are fields of `ProjectInfo` with a default and
  changes of their own, and each addition raises the version of the module.

## 18. Folders of the Design tree

What the user sees of them is in `design-panel.md` (Folders).

### 18.1 What is stored

- `PersistentData::folders` lists each folder as `Folder { id, name, steps }`,
  `steps` being the ids of the steps in it. The order of the steps stays in
  `PersistentData::steps` alone. The list is left out while it is empty, so
  a part without folders reads and saves as before.
- New changes (`ModelingTransaction`):
  - `Group { id, name, steps }` makes a folder of `steps`, all steps from
    the first to the last selected one.
  - `RenameFolder { id, new_name }`.
  - `Ungroup { id, name }`, the name for the history like `Delete`'s.
  - `MoveFolder { id, before, steps }` moves the folder before the step
    `before`, `None` moves it to the end. `steps` are those it held when the
    change was made. The steps it holds when the change applies move, and
    those of `steps` that are in another folder by then, which come back into
    it. One of `steps` that is in no folder stays where it is. When the
    folder is gone, all of `steps` move.
- `Reorder` and `Create` gain `folder: Option<Uuid>`, left out when `None`:
  the folder the step goes into. `Reorder` with the place a step already has
  changes only its folder. A new step gets the folder the marker stands
  inside when it is accepted, so a kept draft stores nothing new.
- Suppress and Delete of a folder are one entry holding one `Suppress` or
  `Delete` per step, so a step someone else puts into the folder meanwhile
  is neither suppressed nor deleted.
- `PersistentUserData::collapsed_folders` holds the ids of the folders this
  user collapsed (`UserChange::SetFolderCollapsed(id, collapsed)`), written
  like an eye (section 6).

### 18.2 How changes apply

After every change the steps of a folder are adjacent and a step is in at
most one folder, whatever was written apart before it:

1. Grouping never moves a step. `Create`, `Reorder`, `Delete` and
   `MoveFolder` are the only changes that touch the order, and an order that
   parts a folder is kept and the folders follow it. A later `MoveFolder`
   takes along what its writer saw in the folder, also a step someone else
   grouped into another folder meanwhile, but not one taken out of it.
2. A step that lands between two steps of one folder is in that folder. The
   steps of a folder moved between two steps of another join that one. Of a
   folder that is gone the steps move without it: another folder all of
   whose steps move comes along whole, and they leave one that keeps a step
   elsewhere.
3. A step that moves leaves its folder, unless its change names it. A
   change naming a folder puts the step before `before` when that step is
   in the folder, else after the folder's last step. An empty folder takes
   it at `before`, and one that is gone is ignored.
4. `Group` takes the stretch of the timeline that starts and ends with a
   listed step and holds the most listed steps after taking off the steps
   not listed (of equal ones the one with more listed steps, then the
   first), and every step in it. So a step moved into the group meanwhile
   joins, and one moved far away stays out. Its steps leave the folders they
   were in. When one folder has steps on both sides of the stretch, the
   steps stay in that folder and the new one is empty.
5. A folder without steps shows nowhere and keeps its id and name, so a step
   someone else put into it meanwhile still finds it. Only `Ungroup` removes
   it.
6. A change naming a missing step or folder does what it does today for a
   missing step: nothing, and a missing `before` means the end.

The state is a function of the entries in key order like everything else
(`history-semantics.md` section 4), so every machine holding the same entries
shows the same folders, and an Undo gives back what was there without its
entry.

### 18.3 Two people apart

Steps `a` to `h`, folder F of `c d e` unless the first change makes it. Both
key orders were run for each pair:

| One | The other | Result |
| --- | --- | --- |
| groups `c d e` | moves `d` to the end | F holds `c e`, `d` stays at the end |
| groups `c d e` | moves `h` or adds a step between `c` and `d` | it is in F |
| groups `c d e` | deletes `d` | F holds `c e` |
| groups `c d e` | groups `c d e` | one folder with the later name |
| groups `c d e` | groups `e f g` | `e` is in the later one, both stay |
| groups `c d e` | groups `b` to `f` | the larger folder |
| groups `c d e` | groups `d` | F holds `c d e` |
| groups `c d e` | moves `d` just past `f` | F holds `c e`, or `c e f d` when the group is later |
| moves F | adds a step in F or drops one into it, also at its end | F at its new place with that step |
| moves F | takes `d` out | F moves without `d` |
| moves F before `h` | groups `g h` | F beside a folder of `g`, or its steps in one folder with `g h` when the move is later |
| moves F before `h` | groups `e f g` | F of `c d e` at its new place, the other folder holds `f g` |
| groups `c d e` and moves that before `a` | groups `c d e` | `c d e` before `a`, in the folder of the later entry: the move brings them back into its own |
| moves F | moves F | the later place |
| moves F before `h` | drops `h` into F | F holds `h`, at its new place or, when the move is later, at its old one |
| ungroups F | drops a step into F | no folder, the step where it was dropped |
| ungroups F | moves F | no folder, the steps moved |
| ungroups F, groups `c d e` as G | moves F | G at the new place |
| ungroups F, groups `e f g` as G | moves F before `h` | `c d e` there in no folder, G holds `f g` |
| ungroups F | renames F | no folder |
| suppresses F | adds a step in F | F holds that step, built |
| deletes F | adds a step in F | F holds that step, built, at its place or, when the delete is earlier, at the end |
| takes the last step out of F | drops a step into F | F holds that step |
| adds a step before `d` in F | deletes `d` or takes it out | the step is in F, at its place or as the last |

Where two results stand in a row, the key order decides which one, the same
on every machine. A step may end after a step that needed it, as with two
single moves today, and then shows its error. Nothing is lost: an Undo of
either change gives the other's result alone.

An older build refuses a log of version 22 (section 2), so no build applies
these changes by other rules.

## Branches and history: what the format needs now

- Each session declares its user and branch (`NewSession`), `MergeBranch`
  imports another branch at the history it took, undo is per session and
  so per branch. The whole log is shared and a branch is a view of it, so a
  guest on its own branch receives the same entries and needs no partial
  format.
- Branch names and parents live in the branch list of the Branches module,
  a new branch starts with a fork from its parent, and the open branch is
  user state on that list (section 14).
- Time travel by date maps a date to the longest run of entries from the
  start of the log, in key order, of which none has a `wall_clock` after
  the date (`History::position_at`). The history row there is the full key
  `(lamport, session)` of the run's last entry, never its lamport alone,
  which entries of other sessions can share. Clocks of peers can disagree,
  which is fine for display: an entry from a clock that ran ahead holds back
  the entries after it, and one from a clock that ran behind can show before
  the time it was made. History shows the view at the full key
  (`Project::read_only_at`), `create_view_at(branch, lamport)` cuts by
  lamport.
- Change descriptions ("Extrude 1 depth 5 to 8") are computed from the
  transaction and the views before and after, never stored. Migrated args
  then describe themselves in the current wording. Nothing to build.
