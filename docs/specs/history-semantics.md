# History semantics: what a writer had seen, frozen history, the review and fixed ids

Status: rules for step 16a of the foundations plan. Nothing here is built
in the app or in the saved format. The owner decided on 2026-12-18 that a
merge happens on its own and the user keeps working with unresolved items
(1.1A, 1.2A, 1.3A), and that Duplicate is one command naming a frozen
source (10.2C). Section 13 lists the rules the drafts of that day settle,
and everything under "Open points" is a proposal. The rules run on three
in memory peers in a prototype written for the tests
(`crates/project/tests/history_semantics/`), natively and on the web
(`cargo make test-wasm`). The stored form of the new
fields waits for the owner's approval after those tests pass (step 21).

Scope: which entries a branch shows at a point of its history, what a new
entry records about the history its writer had, what a merge, a fork, a
pin and a duplicate take and keep, which differences between two writers
need a review and how a choice settles them, Undo and Redo inside all of
this, user state, data with a fixed id created on first use and the
branch list. What the user sees of it (the history timeline, the branch
list, the merge review) is in the specs of steps 17 and 25. Repairs of
the cases that end differently by key order today (a constraint on a
deleted point, two documents with one path, a document in a deleted
folder) belong to step 22.

Builds on: the project log and its compatibility promise
(`saved-format.md` sections 2, 3, 6 and 11), branches as they exist
(`saved-format.md`, "Branches and history"), the material library
(`materials.md`, The library) and Duplicate (`projects.md`).

## Today

Read at 8f1dccfd4.

- An entry is keyed by `(lamport, session)`, compared by clock, then by
  session id. The wall clock time is for display only
  (`crates/project/src/oplog.rs:24`).
- Every entry takes the next clock of the project and is appended at once
  (`new_entry`, `crates/project/src/lib.rs:1029`), and a session starts
  with its `NewSession`. Only `merge_remote` raises the clock above that
  (`crates/project/src/merge.rs:52`).
- The app never calls `merge_remote`, `merge_branch` or `switch_branch`
  (nothing outside `crates/project` does, at 8a68e48ac and at 8f1dccfd4),
  and never writes `MergeBranch` or `Checkpoint`
  (`crates/cadara/tests/every_change.rs:34`, `NEVER_WRITTEN`). So every
  file a user has is on Main and holds `NewSession`, `Changes`, `Undo`,
  `Redo` and `UserState` entries, and each session's entries have
  consecutive clocks. The session is not saved: loading starts a new one
  (`reset_session`, `crates/cadara/src/project_io.rs:265`), so no session
  goes on after a load or in two copies. The 16 baseline projects and the
  two user test files of 2026-11-30 hold exactly that.
- The app saves a new project with an empty log
  (`crates/cadara/src/home.rs:671`). A copy of the file, an export and
  import and a second device keep the project id of the file body. Only
  the example gets a new project id, with the entries of the bundled log
  (`as_new_project`, `crates/cadara/src/ui/example.rs:47`).
- `merge_remote` joins two logs as a set union by key and assumes equal
  content at equal keys (`crates/project/src/merge.rs:35`). It refuses a
  log of another project id (`MergeError::DifferentProject`,
  `crates/project/src/merge.rs:25`). It raises the clock and does not
  start a new session, so a session that goes on after it skips clocks
  (Open work).
- Undo and Redo are walked per session and scope over the whole log
  before any branch is considered (`crates/project/src/resolve.rs:48`,
  `crates/project/src/replay.rs:63`).
- A branch merge is a visibility rule bounded by clocks (`op_is_visible`,
  `crates/project/src/resolve.rs:86`): an entry of the source shows on
  the target when its clock is below the merge's. So an offline entry
  arriving later with a lower clock enters a merge already accepted, and
  an Undo on the source after the merge removes what the target took.
- User state (`UserState` entries, written by `commit_user_state`) applies
  whether or not Undo cancelled anything, only for the user who wrote it,
  on the branches where its session's entries show
  (`crates/project/src/replay.rs:80`).
- No entry records what its writer had seen, so two edits made one after
  the other cannot be told from two made at the same time, and no
  conflict is recorded.
- `CreateData` takes a random id, and creating data again replaces it and
  joins its document again (`apply_change`,
  `crates/project/src/replay.rs:282`).

## 1. Terms

- Key: `(clock, session)`, ordered by clock, then by session. Nothing else
  orders entries, wall time never does.
- Session: the entries one writer wrote between opening and closing a
  project or switching a branch. A session belongs to one user and one
  branch, declared by its first entry (`NewSession`). Its entries have
  rising clocks.
- Position: a key `(c, s)` standing for that entry and every entry of
  session `s` before it.
- History: a set of entries that holds, for each of its entries, every
  earlier entry of the same session. It is written as one position per
  session.
- Heads of a history: the entries of it that no other entry of it lists
  in its own history. The heads and their histories give back the whole
  history (section 2).
- Exposed: an entry a peer has received together with everything its
  writer had seen. Only exposed entries count anywhere below.
- Old entry: an entry written before these fields, without `seen`.
- Branch of a session: the branch of its `NewSession`.
- Import: a merge entry. It records what it took (`taken`). A fork is the
  first import of a branch.
- Route: one way a session reaches a branch, either directly (the session
  is on the branch) or through an import, possibly nested.
- Project wide data: data of a module that declares it project wide, such
  as the branch list. Every branch shows it the same (section 8).
- Root: the project id fixed ids are derived from (section 8).

## 2. What an entry records

- `seen`: the heads of the history its writer had when writing it,
  including the writer's own previous entry. That is every entry the
  writer had exposed, on every branch, not only the branch it edits. User
  state entries record it too (open point 3).
- The history of an entry is the union of each of its heads and the
  history of that head. An old entry has no `seen`, and its history is
  its own session before it. A missing `seen` and an empty list are
  different: the first entry of a new project has an empty list.
- A `NewSession` whose writer's history holds no root records `root`, the
  project id of the writer's project (section 8).
- The clock of a new entry is above every clock in its history. Receiving
  checks it (section 3).
- An import also records `taken`: the heads of the source history the
  review showed, captured when the review opened. `taken` lies inside the
  history its `seen` names.
- A pin and a duplicate record `taken` the same way: the heads of their
  writer's history at the time.
- Receiving, viewing, deriving review items and replay write nothing.
  Only a user's action writes an entry, so two peers never answer each
  other's records.

## 3. Receiving entries

- Entries pass only between peers holding the same project id, checked
  once per connection, and once per file when two copies of a file are
  joined, as `merge_remote` checks today. A connection between two ids
  passes nothing. A guest's local project takes the host's project id
  before it writes anything.
- Refused on arrival: an entry with other content at a key the peer
  holds (in its log, waiting aside or refused), and an entry whose clock
  is not above every head in its `seen`, which also catches an entry
  naming itself or two entries naming each other.
- Refused when its history is exposed: an import, a pin or a duplicate
  whose `taken` names an entry outside the history its `seen` names.
- A refused entry is refused alone (open point 9): the content held first
  stays and the delivery carries on. The peer keeps its key and content,
  reports it once, and lists it in the summary of what it holds, so no
  peer sends it again (step 28). The same entry arriving again is a
  duplicate. An entry naming a refused entry in its `seen` waits aside
  like any entry whose history has not arrived.
- After an exchange that left nothing missing on either side, the peer
  reports the entries still waiting aside: those naming a refused entry
  with that refusal, the others as waiting for entries no peer sent.
- An entry with the same content at a key the peer holds is a duplicate
  and is dropped.
- An entry waits aside until every head in its `seen` is exposed, then it
  is exposed, and so on until nothing more can be.
- An old entry waits aside until the entry one clock below it in its
  session is exposed, unless it is its session's `NewSession`. Old
  sessions have consecutive clocks (Today), so this exposes an old session
  only as a whole prefix, and a `seen` or a `taken` naming an old entry
  names exactly the entries before it (open point 2). The upgrade checks
  this for every file and reports one that fails (section 11).
- Exposing an entry raises the peer's clock above that entry's.
- For entries every peer admitted with one content per key, neither a
  delivery order, a packet boundary, a duplicate nor a dropped packet that
  is sent again later changes what the peer ends with: equal exposed
  entries give equal views, equal review items and equal history. A
  second exchange of two peers holding the same entries adds nothing. Two
  peers that first received different content at one key keep their
  different entries.

## 4. What a branch shows at a history

Everything here is a function of the exposed entries alone. `H` is the
history the view is taken at: all exposed entries for the live view, or
a history row (section 5).

Walk. `Walk(s, p)` is today's walk of one session: the `Changes` and
import entries of session `s` up to clock `p`, in clock order, where an
Undo cancels the newest active entry of its own scope, a Redo restores
the newest cancelled one of its scope, and a new entry of a scope clears
that scope's redo. User state takes no part in it.

Routes. `Routes(b, H)` gives, per session, the positions at which it
reaches `b`:

1. Each session of branch `b` with entries in `H` reaches it at `H[s]`.
2. An import found into a branch reached at some history adds its source
   at the history of `taken`: each session of the source there reaches
   `b` at its position in that history, and the imports into the source
   inside that history are found in turn.
3. The imports found and not yet decided are decided one at a time, the
   one with the highest key first. An import of session `s` counts when
   it is active in `Walk(s, P)`, where `P` is the furthest position at
   which any route found so far, or the history it was found in, includes
   `s`. This is 1.3A for imports: a withdrawal of a nested import counts
   once any surviving route includes it. Deciding from the newest down is
   well founded, since everything an import takes lies in its writer's
   history, below its clock, so only a newer import can bring its session
   past it. An old `MergeBranch` reaches its source's whole history
   (section 11), and this holds only for imports with `taken`.

An import only adds routes, it replaces none. A refresh takes the source
further, and the furthest position decides per session (below), which is
how a later accepted merge updates the earlier import of that source and
undoing the update restores the previous import. Imports made apart both
count, and an import accepted from a review opened before an earlier
import arrived does not drop it. Since `taken` lies in the import's
history, every nested route points at a strictly earlier history, and
branch names are never followed to their live heads.

Effective entries. For each session `s` with routes, let `P` be the
largest position among them. The effective entries of `s` are its
`Changes` entries active in `Walk(s, P)` that some route covers, and its
user state entries that some route covers, whatever the walk. So:

- An entry reaching a branch by several routes applies once.
- Where routes include a session to different positions, the furthest
  position decides, with every Undo and Redo up to there, also one
  imported from the source (decision 1.3A). A route to an earlier
  position can neither bring back an edit the session undid later nor
  apply an edit twice.

State. The effective entries of all sessions apply in key order, the
changes inside an entry in their order, as `apply` does today. Project
wide data is built from every session of `H` instead (section 8).
`Duplicate` and `Pin` read their source branch at the history of their
`taken` (sections 5 and 9).

What follows from these rules:

- An entry arriving after an import with a lower clock than the import,
  or an Undo on the source written after it, is not in the history the
  import took and changes nothing on the target. It shows on the source
  as not yet merged. The next accepted import takes it.
- Undoing an import on the target removes all it brought. Redoing it
  brings back what it took, not what the source holds now. Where another
  route includes one of its sessions further, the furthest position
  decides for that session, so a Redo after a later refresh that saw the
  source undo or withdraw something brings back only what the refresh
  left (1.3A, open point 12).
- Undoing a refresh brings back what the import before it took.
- A source Undo changes the source alone until it is imported. Then it
  counts on the target even while another route still carries the undone
  edit (1.3A).
- Withdrawing a nested import on its branch (undoing it there) reaches a
  target with the next import that includes that Undo, by the same route
  or another one (1.3A). A direct import of the same source stays.
- A fork merged back into its parent brings the parent's own sessions
  only up to the fork point, and the parent's direct route goes further,
  so an Undo on the parent after the fork stands.

## 5. History rows, forks, pins and reviews

- A history row is a full key `k`. Its history is every exposed entry
  with a key up to `k`, which holds everything those entries had seen
  since receiving checks their clocks. A late entry with a lower key
  changes what a row shows when it arrives. Browsing is not frozen.
- Creating a branch writes two entries in the scope of the branch list,
  which no tab undoes: the branch's line in the branch list (section 8)
  and the fork, an import of the parent into the new branch. The branch
  starts at the history its writer had and grows on its own. Undo on the
  new branch never removes the fork, and removing a branch is an action
  of step 26 (open point 6).
- A pin stays at the history it took until the user updates it, which
  writes a new pin.
- A review captures the heads when it opens. Accepting it writes an import
  that takes exactly those, even when the source moved while the review
  was open.

## 6. Competing inputs and the review

A merge never waits for the review. It applies at once, the user keeps
working while items are open, and steps show their normal build errors
(1.1A to 1.3A). The rules below only decide which items are open.

Writes. A write is a field set (`Set`) or a choice (`Resolve`) on a field
of a data, in an effective `Changes` entry that has `seen`. Within one
entry the last write of a field counts. Old entries hold no writes, so an
old write competes with no write, old or new (open point 10). User state
holds no writes.

Input. `w` was an input of `v` when `w` is effective on the branch of
`v`'s session at the history of `v`. Holding another branch on disk is
not using it: an edit on Main written while the writer held an unmerged
edit of Tall competes with that edit once Tall is merged. Two writes are
apart when neither was an input of the other. This holds inside one
session too: A sets 8 mm, undoes it, writes 12 mm in another scope and
redoes 8 mm, and the two compete, since 8 mm was undone when A wrote
12 mm.

Rivals. For a write `w`, its rivals are the writes apart from `w` that
were the input of no other write apart from `w`: of each line of edits
competing with `w`, only the newest counts.

Pairs. Two writes of one field form a competing pair when each is a
rival of the other and they store different values. Values compare as
stored, so an expression and a literal that give the same number still
compete. Two identical values never compete (1.1A): both entries stay
in history, and undoing one leaves the other supplying the value.

Settled. A pair is settled when an effective choice of that field names
both its writes. When the write a choice named for a line is undone and
an older write of that line becomes the newest, the choice did not name
it, and its pair with the other side opens again.

Items. A field of a data that exists in the view gets one open item when
it has an unsettled pair. The item holds the writes of all its unsettled
pairs in key order (its alternatives, with their values, one per write
even when two hold the same value, which the review may show together)
and the value the field shows now. The data, the field, the kind (a
field write) and these keys identify it. Every peer holding the same
entries derives the same items, in the same order. Competing writes to
data that no longer exists open no item (open point 11), and undoing the
deletion brings the item back. Project wide data gets no items.

A later ordinary edit does not close an item, even one made after seeing
both sides (1.2A). It changes the value, and the item shows the original
alternatives and the new current value until someone chooses.

Choices. A choice is one entry in the field's data scope holding one
`Resolve`: the keys of the item it settles and the value it keeps. Keep
writes the current value again, taking an alternative writes its value,
and a new value writes that value. So:

- A choice changes the field like any write and is undone with its value
  in one step. Undoing it reopens the item if both sides are still
  effective, Redo settles it again.
- A choice settles only the keys it names. A write its writer had not
  seen forms a new pair with the newest write of the line it competes
  with, the choice included, and opens a new item.
- Two choices made apart with different values are a competing pair, and
  two with the same value agree.
- When one side of a pair is undone the pair is gone, and it comes back
  with Redo.
- A choice outlives the import it settled: once the import is undone, the
  choice is still a write of its value on the branch, and the value the
  import replaced does not come back.

The plan's exceptions to field writes (a deleted step wins over an edit
to it, constraints and joints whose target is gone, a sketch solved
again after unseen edits, two documents with one path, renames of one
parameter) are repairs of step 22 and step 27 and are not part of these
items.

## 7. Undo and Redo

- Undo stays per session and scope (plan decision 23). An import is one
  unit in the project scope of the session that wrote it, a fork is in
  the branch list's scope (section 5).
- What an Undo reaches is decided by the walk of its own session, so it
  never touches another session's entries. On a branch that imports the
  session, it counts once the import's history includes it (section 4).
- A choice undoes with its value. Undoing the first use of data created
  on first use leaves the data (section 8). User state is never undone.

## 8. Data created on first use and the branch list

Data that belongs to a purpose and not to an edit (the material library,
the branch list, a document's render setup) has a fixed id.

- The fixed id is derived from the root of the project, the purpose and
  the owner, so all writers derive the same id without looking in a view
  first (open point 1). Data with a fixed id exists in no file today, so no
  old id has to be found.
- The root is recorded once by each session that finds none: its
  `NewSession` records the project id of the writer's project when the
  writer's history holds no `NewSession` recording one. The root of a
  history is the id its recording entries hold.
- Every recording entry a peer can hold holds the same id, since entries
  pass only within one project id (section 3). A new project is saved
  with an empty log, and its copies, its exports, its second devices and
  a guest joining before the first edit each record the id they share.
  Copies of a file an old build wrote, edited apart by old builds and
  upgraded apart, record the same id too. Should a log hold two ids,
  which breaks that rule, the lowest recording entry by key decides, the
  same on every peer.
- A copy under a new project id (the example, the local copy of refused
  work, `as_new_project`) keeps the root its log holds, so its fixed ids
  still name the data it holds, and never exchanges entries with its
  source (section 3). Made from a log that holds no root yet (an empty
  or old log), it records its own id. So every user's example, made from
  the bundled old log, has its own root, and a copy of one user's example
  shares that example's. Once the bundled log is saved again by a build
  with these fields it holds a root, and every user's example shares it,
  which is harmless for projects that never exchange entries.
- Duplicate (section 10) copies a document inside the same project, so
  the copy shares the project's root, and data with a fixed id owned by
  the copy gets its own id from its new owner.
- Copying between projects is deferred. When it comes it finds data with
  a fixed id by its purpose and owner, not by its id, and anything that
  holds several projects (a host, a server, a cache across the library)
  keys data by project id and data id.
- Creating it is a change `EnsureData { id, module, owner, purpose }`.
  When the data exists with the same module, owner and purpose, the
  change does nothing and keeps what it holds. When it exists as other
  data, the change is refused and reported. Otherwise it creates the
  data empty and joins it to its owner once.
- The creation and the first content that every peer agrees on (a built
  in material with its built in values) are their own entry in the scope
  of the created data, which no tab undoes. The use (the assignment) is a
  separate entry in the scope of the using data. Undoing the use leaves
  the data and its content.
- Two peers creating the same data offline end with one data holding
  both sides' content. Identical content written by both is two
  identical writes, and different values of one field compete like any
  field (section 6).
- `CreateData` keeps today's behavior for random ids.

The branch list is project wide data (open point 7):

- Its module declares its data project wide. Every branch shows the same
  project wide data, built from the active entries and the user state of
  every session in `H`, whatever its branch, in key order. Writes to it
  on a branch's own route are not applied a second time.
- Creating a branch adds a line, the branch's name with its parent, in
  the branch list's scope (section 5). Two peers creating branches offline
  end with one list holding both.
- The branch a user has open is that user's state of the branch list, so
  every branch shows each user's open branch, and it is never undone.

## 9. User state

User state (the camera, sections, shown and hidden steps and parts, the
open branch) is per user and outside every undo history, as today
(`saved-format.md` section 6).

- A user state entry has `seen` like any entry, is exposed the same way
  and reaches every peer of the project (open point 3).
- It is never undone, takes no undo slot and clears no redo.
- A viewer's user state is the module's `apply` of every user state
  change written as `local`, then of every change of the viewer, each in
  key order (plan decision 19). Every entry of a build before user ids is
  `local`, so each user starts from the cameras, sections and hidden
  parts saved before the upgrade, and the user's own changes act on that
  state: hiding one more part keeps the old hidden ones, and showing a
  part an old build hid, setting a step back to its default or removing
  an old section works for that user alone. This stores nothing.
- It applies wherever a route covers it,
  whatever the walk: on its own branch, and on a branch that imports it
  through the history the import took, as today's visibility does
  (open point 8). User state of project wide data shows on every branch.
- It never competes: two user state writes to one field apply in key
  order and open no item.
- The user state seeded on a duplicate (10.3A) is written beside the
  `Duplicate` and is not copied by it.

## 10. Duplicate

Duplicate is one change, `Duplicate { source, branch, taken, document,
path, map }`, written in the project scope of the session (10.2C):

- `taken`: the heads of the writer's history when duplicating. `map`:
  for every data the source document holds, the fresh id of its copy,
  chosen once by the writer. `document` and `path` are the copy's fresh
  document id and its path.
- Applying it reads the source document on `branch` at the history of
  `taken`. When the source is missing there, or `map` lacks one of its
  data, nothing is created and the change is reported. Otherwise each
  data is copied under its new id, owned by the new document, a reference
  to a data of the copy is remapped to the copy and any other reference
  is kept, and the document is created with the mapped primary and the
  data in their order.
- The copy never follows the live source: a later source Undo, a deleted
  source, an entry arriving later with a lower clock and an import of the
  source undone later all leave it as it was.
- An entry waits for the history it took (section 3), so a copy is never
  built from a partial source.
- Undo removes the copy, Redo brings it back under the same ids. A copy
  received twice is one copy. Two peers duplicating one source make two
  copies even under one path, which step 22 repairs.
- A copy of a copy reads the first copy at its own `taken`, which reaches
  strictly earlier histories.

## 11. Entries written before these fields

- No user file holds an import, a branch other than Main or a
  `Checkpoint` (Today). Old entries replay exactly as today: the walk of
  each session over the whole history, user state wherever its session
  shows, read by every viewer as the `local` baseline (section 9).
- The upgrade checks, on the device that upgrades, that every old session
  starts with its `NewSession` at its lowest clock and goes on at
  consecutive clocks. A file failing it still opens and upgrades, the
  report names its sessions once, and the device keeps working on it,
  since a load exposes its own log without the receive rules. Only
  sharing is held back: other peers hold the entries after the gap aside
  and report them as waiting (section 3). No build wrote such a file
  (Today), but the format 1 API can (Open work).
- An old entry is exposed only with the entries before it in its session
  (section 3).
- No review item is derived from an old entry, and no order of keys is
  read as a writer having seen another entry.
- An old `MergeBranch`, which only test logs hold, replays as today: it
  routes its source below its clock, with the source's walk over the
  whole history. Nothing else here refers to it.
- The prototype reads the 16 baseline projects, which pass the upgrade
  check, and gives, at five clocks each, the same documents, names, data, every transaction applied to
  each data and the user's state as today's replay. It reads random logs
  of today's crate with branches, `MergeBranch` and replica unions too
  and gives the same data as today's replay on every branch and at four
  clocks.

## 12. Worked examples

Each starts from Extrude 1 at 5 mm on Main on three peers A, B and C, each
with a session on Main. Branches Detail and Review start with a fork from
Main. The tests named are in `crates/project/tests/history_semantics/`.

1. Sequential. A writes 8 mm at (10,A). B receives it and writes 12 mm at
   (14,B). C, in every order of the two: 12 mm and no item. C receiving
   B's entry first holds it aside and shows 5 mm until A's arrives
   (`an_edit_made_after_seeing_another_wins_without_review_in_every_order`).
2. Concurrent. As 1, but B has not received A's entry: 12 mm and one item
   with 8 mm and 12 mm. Receiving only B's entry first shows 12 mm without
   an item, which appears with A's
   (`edits_made_without_seeing_each_other_take_the_higher_key_and_list_both`).
3. Keys swapped: A at (14,A), B at (10,B) gives 8 mm with the same item.
   Equal clocks compare by session
   (`swapped_keys_give_the_other_value_with_the_same_review`,
   `equal_clocks_compare_by_session`).
4. Delivery. A writes 6 then 8 mm, B sees both and writes 12 mm and a
   width. Every split of these four into packets, in order and reversed,
   gives the same peer. Packets delivered twice, a dropped packet and a
   reconnect give the same, receiving wrote no entry and a second
   exchange adds none. A forged entry at a known key is refused
   (`packet_boundaries_and_their_order_do_not_change_the_result`,
   `duplicated_and_dropped_packets_converge_and_receiving_writes_nothing`,
   `other_content_at_a_known_key_is_refused`).
5. Bad clocks. B writes 12 mm at (9,B) naming A's 8 mm at (10,A) in its
   `seen`: C refuses it, reports it, shows 8 mm without an item, and B's
   entry naming it waits aside. An entry naming itself is refused, and of
   two entries naming each other the lower is refused on every peer
   (`an_entry_with_a_clock_not_above_its_history_is_refused_alone`,
   `entries_naming_each_other_are_refused_on_every_peer`).
6. Stored is not seen. A writes 8 mm on Tall, B holds it but writes 12 mm
   on Main, then Main imports Tall: one item. Had B imported Tall before
   writing 12 mm, no item
   (`a_branch_stored_on_disk_is_not_seen_until_merged`).
7. An old review. B opens a review of Detail at 8 mm, A writes 9 mm, B
   accepts the review: Main shows 8 mm
   (`accepting_an_old_review_takes_only_the_reviewed_inputs`).
8. Source Undo after a merge. Detail 8 mm, Main imports it and pins it,
   Detail undoes to 5 mm: Main and the pin stay at 8 mm. Main refreshes:
   5 mm. Main undoes the refresh: 8 mm
   (`a_source_undo_after_a_merge_changes_the_source_alone_until_taken`).
9. Undo of an import. Main imports 8 mm and undoes the import: 5 mm.
   Detail writes 9 mm. Main redoes: 8 mm
   (`undoing_a_merge_removes_the_import_and_redo_restores_its_inputs`).
10. Late arrival. C, offline on Detail, sets the width at (12,C). Main
    accepted Detail at (20,B) without it, pinned Detail and forked
    Variant. After C arrives: Main, the pin and Variant show no width,
    Detail shows it, and it shows as not yet merged. The next import takes
    it, the pin waits for its own update
    (`a_late_lower_key_stays_out_of_an_accepted_merge_a_fork_and_a_pin`).
11. Nested. Detail 8 mm, Review imports Detail, Main imports Review: 8 mm.
    Review undoes its import: Review 5 mm, Main 8 mm. Main refreshes
    Review: 5 mm. Undoing the refresh: 8 mm. Had Main also imported
    Detail itself, it stays at 8 mm after the refresh
    (`a_nested_merge_undone_on_its_branch_reaches_main_on_refresh`,
    `a_direct_import_survives_withdrawing_a_nested_route`).
12. A withdrawal by another route (1.3A for imports). As 11 after Review
    undoes its import, A forks Other from Main and imports Review into it
    (5 mm), and Main imports Other: Main 5 mm, since Main now includes
    Review's session up to its Undo. Undoing that import: 8 mm
    (`a_withdrawn_nested_import_counts_when_it_arrives_by_another_route`).
13. One edit, two routes (1.3A). As 11, and Main also imported Detail.
    Detail undoes 8 mm, Main refreshes Detail while Review still carries
    8 mm: Main 5 mm, Review 8 mm. Undoing the refresh: 8 mm. An additive
    edit taken by both routes counts once
    (`one_edit_taken_twice_follows_the_furthest_position_of_its_session`,
    `an_additive_edit_taken_by_two_routes_applies_once`).
14. Redo after a refresh. A sets 8 mm on X, Detail imports X, B imports
    Detail into Main (8 mm) and undoes that import (5 mm). Detail
    withdraws its import of X, C refreshes Detail into Main (5 mm), B
    redoes its import: Main 5 mm, since Detail's session counts at the
    refresh's position. Undoing the refresh gives B's 8 mm back
    (`redoing_an_import_follows_the_furthest_position_a_later_refresh_took`).
15. A fork merged back. B writes 8 mm on Main, A forks Tall, B undoes,
    A edits the width on Tall, Main imports Tall: 5 mm and the new width
    (`a_fork_merged_back_cannot_revive_an_undo_on_its_parent`).
16. Two imports of one source. B imports Detail at 8 mm. A undoes, C
    imports Detail without B's import: in either exchange order Main shows
    5 mm. C importing Detail before 8 mm reached it, with a higher key
    than B's import, does not drop B's 8 mm, and neither does C accepting
    a review it opened before B's import reached it
    (`concurrent_imports_of_one_source_converge_in_either_order`,
    `an_import_written_without_the_earlier_one_does_not_replace_it`,
    `an_import_from_a_review_opened_before_an_earlier_import_does_not_drop_it`).
17. Rows and pins. C writes the width at (12,C) offline, B writes at
    (14,B) and pins. The row at (14,B) shows the width once C arrives, the
    pin does not (`a_late_entry_moves_history_rows_but_not_a_pin`).
18. Identical inputs (1.1A). A and B both write 8 mm: no item, both
    entries stay. A undoes: still 8 mm from B
    (`identical_concurrent_inputs_stay_in_history_without_review`).
19. An expression `w` giving 8 mm and a literal 8 mm compete
    (`an_expression_and_a_literal_of_equal_value_still_compete`).
20. A later edit (1.2A). After example 2, C writes 10 mm: Main 10 mm, the
    item still offers 8 and 12 mm with 10 mm as current
    (`a_later_ordinary_edit_does_not_close_the_review`).
21. Choices. Keep closes the item at 12 mm, its Undo reopens it, Redo
    closes it. Taking 8 mm changes the value and closes it, its Undo gives
    12 mm and the item. A new 9 mm closes it. A write of 15 mm made
    without seeing the choice opens a new item of the choice and 15 mm.
    Two choices made apart with different values open an item, with the
    same value none. Undoing one side drops the item, Redo brings it back.
    Of A's 6 and 8 mm only 8 mm is offered, and once A undoes 8 mm after a
    choice named it, 6 mm and 12 mm form an item again
    (`keeping_the_current_value_is_an_explicit_choice_that_undoes`,
    `choosing_the_other_value_changes_it_in_one_undoable_unit`,
    `choosing_a_new_value_settles_the_item`,
    `an_older_choice_does_not_dismiss_a_write_it_had_not_seen`,
    `two_choices_of_different_values_compete`,
    `undoing_one_side_drops_the_item_and_redo_brings_it_back`,
    `one_line_of_edits_offers_only_its_latest_value`,
    `a_choice_settles_a_pair_only_when_it_names_both_writes`).
22. More items. A's own 8 mm, undone while A wrote 12 mm in the project
    scope and redone, competes with that 12 mm. 8 mm from A, 12 mm from B
    and 8 mm from C list three alternatives. The Part deleted after
    example 2 drops the item, undoing the deletion brings it back
    (`two_writes_of_one_session_compete_when_one_was_undone_while_the_other_was_written`,
    `three_writes_list_each_alternative_also_equal_values`,
    `competing_writes_to_deleted_data_open_no_item`).
23. First use on two peers. A assigns Steel, B assigns PLA, both offline
    without a library. C receives B first. All end with one library, two
    definitions and both assignments. Undoing A's assignment leaves both
    definitions and B's assignment
    (`first_use_on_two_peers_gives_one_library_with_both_definitions`).
24. PLA on both sides: one library, one PLA, no item. Two different
    densities compete. Creating the library again keeps it, creating it
    as other data is refused. A copy of the project keeps using its
    library, also when it first uses it on a branch forked before the
    library existed and merges that branch back
    (`one_built_in_material_on_two_peers_is_one_definition`,
    `creating_data_at_a_fixed_id_keeps_its_contents_and_refuses_another_kind`,
    `a_copy_of_a_project_keeps_its_library`,
    `a_copy_using_a_library_first_on_a_branch_forked_before_it_keeps_one_library`).
25. Branches. A creates Detail and B creates Review offline: Main, Detail
    and Review each show one list with both. A's next project Undo on
    Detail after undoing its edit leaves Detail as forked. A's open branch
    is Detail and B's is Main on every branch, after A's Undo too
    (`the_branch_list_shows_every_branch_on_every_branch`,
    `the_fork_is_outside_the_undo_of_its_branch`,
    `the_open_branch_is_user_state_of_each_user_on_every_branch`).
26. Duplicate. Part at 8 mm is duplicated. The source undoes to 5 mm, an
    older offline entry of the source arrives, the source is deleted, a
    peer receives everything in reverse: the copy shows 8 mm throughout
    (`a_copy_stays_through_source_undo_a_late_lower_key_and_deletion`).
27. More copies. A copy of a copy keeps 9 mm after the first copy is
    undone. A copy received twice is one, two peers make two. Undo and
    Redo keep the ids. A copy of a part imported from Detail keeps 8 mm
    after both imports are undone. References inside are remapped. An
    incomplete map creates nothing. A copy waits for the history it took
    (`a_copy_of_a_copy_reaches_an_earlier_revision_and_outlives_its_source`,
    `a_copy_received_twice_is_one_copy_and_two_peers_make_two`,
    `undo_and_redo_of_a_copy_keep_its_ids`,
    `a_copy_made_from_an_imported_source_keeps_it_after_the_imports_are_undone`,
    `a_copy_remaps_its_own_references_and_keeps_outside_ones`,
    `an_incomplete_copy_creates_nothing`,
    `a_copy_waits_for_the_history_it_took`).
28. Old entries with a gap. A, an old build, writes (0,A) its session,
    (1,A) the part, (2,A) 5 mm, (3,A) 8 mm and (4,A) the width. B receives
    all but (3,A): (4,A) waits, B shows 5 mm, then pins, duplicates and
    forks Detail. When (3,A) arrives B shows 8 mm and the width, and the
    pin, the copy and Detail stay at 5 mm without the width. An old
    session without its `NewSession` waits whole, and every order of the
    five entries exposes only whole prefixes and ends the same
    (`an_old_entry_waits_for_the_entries_before_it_in_its_session`,
    `an_old_session_waits_whole_for_its_first_entry`,
    `every_order_of_old_entries_exposes_only_whole_session_prefixes`).
29. Old copies. The file of 28 is copied twice and each copy edited by an
    old build, then two of them upgrade and sync: no item. A then writes
    7 mm without the third copy's old 20 mm, which arrives later: no item
    (`old_copies_edited_apart_and_upgraded_raise_no_item`).
30. Today's logs. The 16 baselines and random logs of today's crate replay
    as today (section 11; `real_projects_replay_as_today`,
    `logs_written_before_the_new_fields_replay_as_today`).
31. An empty project copied. A creates the project, which is saved with
    an empty log. B opens a copy of the file and C joins before the first
    edit. A uses Steel and creates Detail, B uses PLA and creates Review,
    C moves its camera, each before they meet: three first entries, each
    recording the project id. After they meet every peer shows one
    library with Steel and PLA and one branch list with Detail and Review,
    on every branch. Two copies of an empty file an old build edited apart
    end the same once upgraded, and so does an old file on three devices,
    each edited apart, upgraded apart, using a material and creating a
    branch, with a guest, in every order of first deliveries
    (`copies_of_an_empty_project_share_one_library_and_one_branch_list`,
    `old_copies_of_an_empty_project_continued_apart_share_one_root`,
    `an_old_file_on_three_devices_and_a_guest_share_one_root_in_every_order`).
32. New project ids. A copy under the new id Q of a project whose log
    records P keeps using P's library, also on a branch it forks. A copy
    made under a new id while the log was still empty records its own id.
    D, a copy of A's empty project under Q, uses PLA while A uses Steel. C,
    a peer of P, connecting to D gets nothing, then gets A's entries and
    uses ABS: one library with Steel and ABS. A guest joining a host takes
    the host's id, moves its camera and uses PLA before the first entry
    arrives: one library
    (`a_copy_under_a_new_project_id_keeps_the_root_its_log_holds`,
    `entries_pass_only_between_peers_of_one_project_id`,
    `a_guest_takes_the_hosts_project_id_before_writing`).
33. Examples. Two users' examples made from the bundled old log get their
    own libraries. A copy of one user's example keeps that example's
    (`two_examples_from_one_bundled_log_get_their_own_roots`).
34. Receive checks. A merge, a pin and a duplicate of B taking A's 8 mm,
    which B had not received, are refused, also by a peer holding 8 mm.
    One bad entry delivered three times is reported once. A faulty writer
    W exposes a bad entry and writes on top of it: syncing with W ends,
    every other peer reports the bad entry once, reports W's later entry
    as waiting and is offered neither again. An old session with clocks
    0, 1, 2 and 10 is reported at the upgrade, the device writes 9 mm and
    shows it, and a peer syncing with it shows 5 mm and reports the entry
    at 10 and the device's new session as waiting
    (`a_taken_outside_the_writers_history_is_refused`,
    `a_refused_entry_is_kept_reported_once_and_not_sent_again`,
    `an_old_session_with_a_gap_opens_and_is_held_back_only_from_sharing`).
35. A choice outlives its import. Main 12 mm from B, Detail 8 mm from A,
    Main imports Detail and C takes 8 mm. B undoes the import: Main 8 mm,
    no item (`a_choice_outlives_withdrawing_the_import_it_settled`).
36. The `local` baseline. An old build saves a camera, hides part p,
    shows step s1 against its default and adds section x, and the install
    gets its user id A with the upgrade: A and B see all four. A moves the
    camera: A sees its own, B the old one. A hides q: A sees p and q
    hidden, B only p. A shows p, sets s1 back to its default and removes
    x: A sees none of the three, B all of them
    (`user_state_an_old_build_wrote_is_a_baseline_for_every_viewer`,
    `a_first_new_hide_keeps_the_parts_an_old_build_hid`,
    `what_an_old_build_hid_or_set_can_be_undone_by_each_user`).

`random_histories_converge_in_every_delivery_order` runs 200 seeds and
`random_histories_converge_on_a_thousand_seeds` (ignored, run by `cargo
make verify-all`) 1000. Four in ten seeds start from a file an old build
wrote, with copies edited apart by old builds and upgraded peers that
received part of it, three in ten from an empty project copied and
joined, each peer writing its first entries, first uses and branches
before they meet. Each seed then writes 60 random actions on three
peers (edits, expressions, additive edits, Undo and Redo in both scopes,
branch switches and forks, imports with old reviews, choices on any
branch, first uses, duplicates, pins, user state) with random deliveries
that shuffle, split, duplicate and drop entries. A second generator mixes
in two sequences: an edit imported by one route, undone at its source and
brought by a nested route to the same branch, and two peers choosing for
one item apart. In half the seeds every peer then receives, twice and
in its own order, entries a faulty writer could send: one with a clock
below its history, one naming it, and an import taking an entry outside
its history. Every peer then holds the same entries, view, items and
history and reports the same refusals once each, a fourth peer receiving
everything in another order too, every pin and copy still effective
shows its source as its writer saw it when writing, every history row
holds what its entries had seen, and every branch shows one library and
one branch list naming every branch a session was opened on. The run
prints how often it drew imports, imports taking a nested import, routes
of one session disagreeing (1.3A), choices and choices made apart, old
entries and old entries waiting for their session, empty projects
copied, roots recorded apart, forged entries, branches checked in the
list, user state and the pins and copies checked, and fails when one
falls below its share of the seeds. A failure prints its seed.

## 13. Rules the drafts settle

The drafts of 2026-12-18 (`history.md`, `duplicate.md`) and today's code
settle these, beyond the owner's decisions:

- A choice is a write of the value it keeps, so Keep writes the current
  value again and two choices made apart compete by value (1.2A;
  `history.md`: "Keep the choice and its value together for Undo", "Two
  competing choices of different values are themselves competing
  writes").
- Of each line of edits competing with a write, only the newest is an
  alternative (`history.md`: "Within one line of edits, the later edit
  replaces the earlier candidate").
- "Input" means effective on the writer's branch at its history, not
  merely held (`history.md`: "Merely storing another branch on disk does
  not mean the edit used its values"), with the consequences in section 6.
- Imports made apart both count, and a refresh covers an earlier import
  per session by the furthest position (`history.md`: "For repeated
  imports of one source, a refresh replaces the observations it
  supersedes. Retain independent concurrent imports until a refresh
  covers them. Combine included session prefixes before deciding whether
  the original edit is active", "Remove contributions reachable only
  through a withdrawn nested merge"). The furthest position with 1.3A
  for imports gives what the replaced observations would, without a rule
  naming which import a refresh supersedes, which imports made apart and
  an old review accepted late would need.
- A duplicate whose map misses a data of the source creates nothing and
  is reported (`duplicate.md`: "Reject an incomplete owned-data copy
  atomically").
- An import counts for the branch it names as `into`, whichever branch
  its writer's session is on, as `MergeBranch` does today. The host
  checks the destination of a merge (`plan-foundations.md`, decision on
  the first sessions: "checks the payload and the destination of every
  merge").
- User state written as `local` is a baseline every viewer inherits,
  with the viewer's own on top (`plan-foundations.md`, decision 19:
  "`local` entries are a baseline for every viewer, with the viewer's own
  changes on top field by field"). The real user state clears by removal
  (showing a part, a step back to its default, removing a section), so
  "on top" means the viewer's changes applied after the `local` ones, not
  a field of the viewer covering the same field of `local` (section 9).
- A `taken` lies inside its writer's history (section 2), so receiving
  refuses one that does not, as it refuses a clock below the history
  (`plan-foundations.md`, step 29: "clock bounds"; `history.md`: "Every
  nested edge points to earlier captured inputs").

## Open points

Each gives the question, the options with what each stores, and the pick
the prototype follows. 1 to 7 shape the stored bytes, 8 to 12 store
nothing and change only how entries replay, so they can be settled later
but before step 21 ships, since no rule may change the replay of a log
written before it.

1. The root of fixed ids. Data such as the material library gets an id
   every peer derives on its own, from something all copies of a project
   share. A new project is saved with an empty log, so copies made before
   the first edit share no entry, only the project id.
   - A (pick): each session that finds no root in its history records the
     project id in its `NewSession`, and entries pass only between peers
     of one project id, checked per connection, a guest taking the host's
     id first (section 3). Stores one project id on those session starts,
     in practice once per device that starts on an empty or old log.
   - B: creating a project writes a first entry at once, and the root is
     that entry's key. Stores one more entry per new project, and still
     needs A's rule for empty files and old files copied before their
     first edit, which have two first entries.
   - C: a random lineage id written once into the log. Stores one id, and
     copies of an empty log write two different ones.
2. Old entries proven complete. A peer must know it holds every old entry
   before the one a new entry names, but old entries name nothing. Every
   build wrote a session's entries at consecutive clocks starting with
   its `NewSession`.
   - A (pick): an old entry waits for the one a clock below it. The
     upgrade reports a file whose old sessions skip clocks and opens it,
     and only its sharing is held back. Stores nothing.
   - B: the first version 2 entry a device writes records, per old session
     it names, the number of its entries, and an entry naming an old head
     waits for that many. Stores one number per old session per device
     that upgrades, and also makes a file with gaps shareable, which no
     build wrote but the format 1 API can (Open work).
3. User state in the history. The camera, sections and hidden parts are
   per user and never undone, and a later entry of any kind may follow
   one. Including them in the history order means every peer holds every
   user's state.
   - A (pick): user state records `seen` like any entry and reaches every
     peer, and a viewer's state is every `local` change, then its own,
     applied in key order (section 9). Stores `seen` on every user state
     entry (part of the 0.7 % to 3 % measured), and nothing for the
     `local` rule.
   - B: no `seen` on user state, kept out of other entries' history, so it
     can stay on its user's devices. Stores nothing on it, but an entry
     can then follow a user state entry its reader cannot check, and the
     `local` baseline of old files still has to reach every peer.
4. The form of `seen`. Each entry names the history its writer had, and
   the history can be named by its last entries or by a position per
   session.
   - A (pick): the heads, the entries of the history no other entry of it
     names, usually one or two keys. Stores a short list per entry.
   - B: one position per session ever seen. Stores a list growing with
     every session of the project, since each opening starts one,
     repeated on every entry.
5. What a pin and a duplicate record as `taken`. They keep their source
   as their writer saw it, so they name a history.
   - A (pick): the writer's whole history, as heads. Stores the heads.
   - B: only the positions of the sessions reaching the source branch.
     Stores a list that can be shorter, but whose content depends on the
     route rules of the writer's build.
6. Undoing the creation of a branch. A branch starts with a fork, an
   import of its parent, and Undo on the new branch walks the entries of
   its session.
   - A (pick): the fork and the branch's line are in the branch list's
     scope, which no tab undoes, and removing a branch is its own action
     (step 26). Stores the scope on two entries.
   - B: the fork in the project scope, an Undo of it deleting the branch.
     Stores the same, and needs a rule for a branch others edited.
7. The branch list and the open branch. Every branch shows the list of
   branches, and each user has one branch open.
   - A (pick): project wide data with a fixed id, a line per branch in an
     ordinary entry, and the open branch as user state on it. Stores
     `EnsureData`, one `Set` per branch and one user state entry per
     switch.
   - B: a payload of its own for creating a branch, read by every view,
     and the open branch in a field of the file body. Stores a new
     payload and a body field, which differs per device.
8. User state across imports. An import brings what its source's
   sessions wrote, and user state is written in those sessions too.
   - A (pick): user state applies wherever a route covers it, as today's
     visibility does. Stores nothing.
   - B: user state applies only on the branch it was written on. Stores
     nothing.
9. A refused entry. A peer refuses an entry that breaks a receive rule,
   and the rest of the delivery may be fine.
   - A (pick): refuse that entry alone, keep it and report it once, and
     let entries naming it wait. Stores nothing in the log, the peer keeps
     the refused entries beside it.
   - B: refuse the whole delivery from that peer. Stores nothing.
10. Old writes and new writes. Old entries record nothing seen, so
    whether a new writer had an old write as an input can only be guessed
    from whether it held it.
    - A (pick): old writes never compete, with old or new ones (example
      29). Stores nothing.
    - B: an old write competes with a new write whose history does not
      hold it. Stores nothing.
11. Competing writes to deleted data. Two writes competing for a field of
    a step that is then deleted have nothing to show.
    - A (pick): no item until the deletion is undone, step 22 reports the
      lost edits. Stores nothing.
    - B: an item with no current value. Stores nothing.
12. Redo of an import after a refresh. B undoes its import of Detail,
    Detail then withdraws an edit and C refreshes Detail on Main, and B
    redoes its import (example 14). The draft says both "Redo restores
    exactly its original inputs" and "use the furthest included position"
    (1.3A).
    - A (pick): the furthest position decides, so the Redo brings back
      only what the refresh left (5 mm). Undoing the refresh gives 8 mm.
      Stores nothing.
    - B: a redone import brings back exactly what it took (8 mm) until the
      next refresh. Stores nothing, and needs per route positions for
      redone imports, so one edit could count on one route and not on
      another.

## Open work

- A format 1 union must not continue the session it merged into: today
  `merge_remote` raises the clock and keeps the session, so an edit after
  it skips clocks in that session. A test against the real `Project` at
  8f1dccfd4 shows it: project `a` edits (session S1 at clocks 0 and 1),
  `b = a.fork_replica(..)` edits twice (S2 at 2, 3 and 4),
  `a.merge_remote(&b)` and `a` edits again, and `a.to_bytes` holds S1 at
  0, 1 and 5. The fix is that `merge_remote` resets the session, with a
  test that no path of the API writes a session with a gap. It is a
  precondition of step 18a, the first caller of a union, and is not on
  this branch, which changes nothing under `crates/*/src`.
