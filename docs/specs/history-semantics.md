# History semantics: what a writer had seen, sessions, frozen history, the review and fixed ids

Status: rules of step 16a of the foundations plan, stored by format
version 2 (`saved-format.md` section 14, step 21). The owner decided on
2026-12-18 that a merge happens on its own and the user keeps working with
unresolved items (1.1A, 1.2A, 1.3A), and that Duplicate is one command
naming a frozen source (10.2C). Section 13 lists the rules the drafts of
that day settle. The points that were open are settled by the lead's
decisions on the format review of 2026-12-20, which the owner delegated
(section 15). A prototype in the tests states the rules on three in
memory peers (`crates/project/tests/history_semantics/prototype/`), and
each of its peers holds a real `Project` that takes every entry in its
stored form: what a branch shows, the review items, what a delivery
holds aside and refuses, and user state are compared with the
prototype's after every step, natively and on the web (`cargo make
test-wasm`). The comparison skips a log in which a writer's `seen` leaves
out its own previous entry, where the real replay reads history as what
the names reach (section 15, point 5) and the prototype does not.

Scope: which entries a branch shows at a point of its history, what a new
entry records about the history its writer had, what a session is, what
a merge, a fork, a pin and a duplicate take and keep, which differences
between two writers need a review and how a choice settles them, Undo
and Redo inside all of this, user state, data with a fixed id created on
first use, the branch list, and what a peer can do between two packets of
a delivery. What the user sees of it (the history
timeline, the branch list, the merge review) is in `history.md` and
`branches.md`. Repairs of the cases that would end differently by key
order (a constraint on a deleted point, two documents with one path, a
document in a deleted folder) are in section 16.

Builds on: the project log and its compatibility promise
(`saved-format.md` sections 2, 3, 6 and 11), branches as they exist
(`saved-format.md`, "Branches and history"), sessions across branch
switches (`branches.md` section 8, step 24), the material library
(`materials.md`, The library) and Duplicate (`projects.md`, and
`duplicate.md` section 6.3 for the render setup of a copy).

## Before format version 2

The app and the crate as these rules found them, at ff8cdea23. "Today"
below means this state, and the line numbers are of that commit.

- An entry is keyed by `(lamport, session)`, compared by clock, then by
  session id. The wall clock time is for display only
  (`crates/project/src/oplog.rs:24`).
- Every entry takes the next clock of the project and is appended at once
  (`new_entry`, `crates/project/src/lib.rs:1029`), and a session starts
  with its `NewSession`. Only `merge_remote` raises the clock above that
  (`crates/project/src/merge.rs:52`).
- The app never calls `merge_remote`, `merge_branch` or `switch_branch`
  (nothing outside `crates/project` does, at 8a68e48ac and at ff8cdea23),
  and never writes `MergeBranch` or `Checkpoint`
  (`crates/cadara/tests/every_change.rs:34`, `NEVER_WRITTEN`). So every
  file a user has is on Main and holds `NewSession`, `Changes`, `Undo`,
  `Redo` and `UserState` entries, and each session's entries have
  consecutive clocks. The session is not saved: loading starts a new one
  (`reset_session`, `crates/cadara/src/project_io.rs:264`), so no session
  goes on after a load or in two copies. The baseline projects and the
  two user test files of 2026-11-30 hold exactly that.
- The app saves a new project with an empty log
  (`crates/cadara/src/home.rs:670`). A copy of the file, an export and
  import and a second device keep the project id of the file body. Only
  the example gets a new project id, with the entries of the bundled log
  (`as_new_project`, `crates/cadara/src/example.rs:48`).
- `switch_branch` started a new session at those commits, so each switch
  ended the session of the branch left. Now it parks the session and
  resumes it on switching back (section 2, `branches.md` section 8).
- `merge_remote` joins two logs as a set union by key and assumes equal
  content at equal keys (`crates/project/src/merge.rs:35`). It refuses a
  log of another project id (`MergeError::DifferentProject`,
  `crates/project/src/merge.rs:26`). It raises the clock and ends the
  current session, so the next change starts a new one and no session
  skips a clock (`crates/project/tests/sessions.rs`). Undo after a union
  therefore starts over, as after opening the project.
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
- Session: the entries one writer wrote on one branch while the project
  stayed open. Switching to another branch parks it, switching back
  resumes it, and closing the project ends every session (`branches.md`
  section 8). A session belongs to one user and one branch, declared by
  its first entry (`NewSession`). Its entries have rising clocks, with
  gaps where its writer wrote on other branches.
- Reach: an entry names the entries of its `seen`, and an old entry the
  entry before it in its session. The entries `X` reaches are `X` and
  every entry they name, and so on.
- History: a set of entries holding every entry its entries reach. It is
  stored as its heads and read as the entries they reach, never as one
  position per session, so an entry a faulty writer adds inside the past
  of a session later stays out of a history taken before it (section 15,
  point 5). For entries written by the rules, the entries of one session
  in a history are a prefix of the session.
- Heads of a history: the entries of it that no other entry of it lists
  in its own history. The heads and their histories give back the whole
  history (section 2).
- Exposed: an entry a peer has received together with everything its
  writer had seen. Only exposed entries count anywhere below.
- Old entry: an entry written before these fields, without `seen`.
- Branch of a session: the branch of its `NewSession`, the one with the
  lower key should a log hold two (section 3).
- Import: a merge entry. It records what it took (`taken`). A fork is the
  first import of a branch.
- Shown branch: Main, and a branch whose fork the peer has exposed
  (section 5).
- Route: one way a session reaches a branch, either directly (the session
  is on the branch) or through an import, possibly nested.
- Project wide data: data of a module that declares it project wide, such
  as the branch list and the project info. Every branch shows it the same
  (section 14).
- Root: the project id fixed ids are derived from (section 14).

## 2. What an entry records

- `seen`: the heads of the history its writer had when writing it, and
  the previous entry of its own session, also when a head reaches it.
  That is every entry the writer had exposed, on every branch, not only
  the branch it edits. The first entry of a resumed session names what
  arrived and what its writer wrote on other branches while it was
  parked. User state entries record it too.
- The history of an entry is the union of each of its heads and the
  history of that head. An old entry has no `seen`, and its history is
  its own session before it. A missing `seen` and an empty list are
  different: the first entry of a new project has an empty list.
- A `NewSession` whose writer's history holds no root records `root`:
  the root its host gave a guest on joining, else the project id of the
  writer's project (section 14). It also records the writer's display
  name, when the install has one.
- The clock of a new entry is one above the highest clock its `seen`
  names, 0 when it names none (`saved-format.md` section 14.2). The entry
  with the highest clock of a history is always a head, so that is one
  above every clock its writer holds. Receiving checks it (section 3).
- An import also records `taken`: the heads of the source history the
  review showed, captured when the review opened. `taken` lies inside the
  history its `seen` names.
- A pin and a duplicate record `taken` the same way: the heads of their
  writer's history at the time. A fork records the heads of the history
  it starts at: the writer's whole history for the newest point of the
  open branch, the heads of a history row for a past point or a
  previewed branch, which lie strictly inside `seen` (section 5).
- Receiving, viewing, deriving review items and replay write nothing.
  Only a user's action writes an entry, so two peers never answer each
  other's records. One exception: a window that joins another's log in which
  a branch is deleted that it has a draft on writes one entry that lists the
  branch again (`branches.md` section 2). It answers a user's deletion, and
  the window that deleted has no draft there, so no entry follows it.

## 3. Receiving entries

- Entries pass only between peers holding the same project id, checked
  once per connection, and once per file when two copies of a file are
  joined, as `merge_remote` checks today. A connection between two ids
  passes nothing. A guest's local project takes the host's project id and
  the host's root before it writes anything, so a guest of a copy made
  under a new id derives the fixed ids its host does (section 14).
- Refused on arrival: an entry with other content at a key the peer
  holds (in its log, waiting aside or refused), an entry whose clock
  is not one above the highest head in its `seen`, which also catches an
  entry naming itself or two entries naming each other, and an entry the
  stored form makes invalid: fields or changes its kind of entry cannot
  carry, an `EnsureData` at another id than the one derived for it and
  the rest of `saved-format.md` section 14.11. So no entry can use up the
  clocks other writers need (`saved-format.md`, "Clocks can't be used up
  by a peer").
- Refused when its history is exposed: an import, a pin or a duplicate
  whose `taken` names an entry its `seen` does not reach, or that reads a
  branch other than Main at a history holding no fork of that branch.
  Reaching follows what each entry names, its `seen` and for an old
  entry the entry before it in its session, never a position, so a key
  inside a gap of a session's clocks is never reached, whether an entry
  arrives there later or not. Neither check depends on what else arrived
  first, and replay never looks up an entry that is not there.
- Two session starts of one session, which no build writes: the start
  with the lower key declares the session's user and branch on every
  peer, the other declares nothing and is reported once. A resumed
  session writes no second start. No other entry is refused for it. The host
  of a live session takes no second start from a guest (`sync.md` section 8).
- A refused entry is refused alone (section 15, point 7): the content held first
  stays and the delivery carries on. The peer keeps its key and a hash of
  its content beside the project file, outside the format,
  reports it once, and lists it in the summary of what it holds, so no
  peer sends it again (`sync.md`). The same entry arriving again is a
  duplicate. An entry naming a refused entry in its `seen` waits aside
  like any entry whose history has not arrived.
- The host of a live session checks what a guest writes before the project
  gets it (`sync.md` section 8). What it refuses there leaves no key in the
  project, and neither does what names it, which is refused with it.
- An entry of another peer holding a text, a number or a time past the bounds of
  `sync.md` section 7 is refused the same way, judged from the entry alone.
- After an exchange that left nothing missing on either side, the peer
  reports the entries still waiting aside: those naming a refused entry
  with that refusal, the others as waiting for entries no peer sent.
- An entry with the same content at a key the peer holds is a duplicate
  and is dropped.
- An entry waits aside until every head in its `seen` is exposed, then it
  is exposed, and so on until nothing more can be. The whole entry is
  kept while it waits, over a restart too (`saved-format.md` section
  14.16), and only as long as it is there does the peer count it as held.
- The app may leave an entry waiting aside although its history is there,
  until a copy of the project replayed the log with it off the drawing
  thread. Such an entry is not exposed yet, so what the user writes
  meanwhile does not name it and is concurrent with it.
- An entry that crashes that replay stays aside with everything that
  builds on it until the project opens again, which tries it once more.
  The app says `A change by another person in Bike could not be read. It
  and what builds on it are left out.` and shows the rest. On the web the
  crash ends the page.
- An entry holding data of a module this build does not know waits too,
  since no view could show it. A live session never sends one, as both
  sides check their versions first.
- An old entry waits aside until the entry one clock below it in its
  session is exposed, unless it is its session's `NewSession`. Old
  sessions have consecutive clocks (Before format version 2), so this exposes an old session
  only as a whole prefix, and a `seen` or a `taken` naming an old entry
  names exactly the entries before it (section 15, point 1). The upgrade checks
  this for every file and reports one that fails (section 10).
- Exposing an entry raises the peer's clock above that entry's.
- For entries every peer admitted with one content per key, neither a
  delivery order, a packet boundary, a duplicate nor a dropped packet that
  is sent again later changes what the peer ends with: equal exposed
  entries give equal views, equal review items, equal history and equal
  reports. A second exchange of two peers holding the same entries adds
  nothing. Two peers that first received different content at one key
  keep their different entries.
- No received entry makes a peer panic or loop: whatever its `seen`,
  `taken`, keys and payload, it is refused, waits aside or replays.

## 4. What a branch shows at a history

Everything here is a function of the exposed entries alone. `H` is the
history the view is taken at: all exposed entries for the live view, or
a history row (section 5).

Positions. `X[s]` is the set of the entries of session `s` in a history
`X`, its position there. For entries written by the rules it is a prefix
of the session, so it stands for its last entry, and of two positions of
one session the larger holds the other. Where this section takes the
furthest of several positions, it takes their union, which is the
furthest for entries written by the rules.

Walk. `Walk(s, p)` is today's walk of one session: the `Changes` and
import entries of session `s` in the position `p`, in clock order, where an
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
   (section 10), and this holds only for imports with `taken`.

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
changes inside an entry in their order, as `apply` does today.
`DuplicateDocument` and a pin read their source branch at the history of their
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
  left (1.3A, section 15, point 10).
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
- Creating a branch writes the fork, an import into the new branch, as
  the first entry of the new branch's session after its start, in the
  forks scope, which no tab undoes. From the newest point of the open
  branch it takes the writer's whole history. From a past point, of the
  open branch or of a previewed one, it imports that branch and takes the
  heads of the history row (`branches.md` section 4). Then the branch's
  line in the branch list (section 14), in the list's scope, which no tab
  undoes either. The branch starts at that history and grows on its own.
- A branch other than Main shows once an import into it is exposed: its
  fork, or a later import whose writer held the fork. A branch of old
  entries shows once a session on it is exposed. Only a shown branch can
  be opened, forked, imported, pinned or duplicated from, so a peer that
  holds a branch's session start but not its fork neither shows the
  branch nor lets a child start from it empty.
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
old write competes with no write, old or new (section 15, point 8). User state
holds no writes.

The parameters a placed part sets for itself are one field each
(`InstanceChange::ChangeOverrides`), a reset storing that it follows the part
again. Before version 24 of the Assembly module one change stored the whole
table (`SetOverrides`), which still replays so. It writes every parameter of
the part as a whole (below), one the table leaves out as a reset. A choice
written then for a whole table settles each parameter.

A drag, an arrow or a typed number of a part, a Move step or a reference
image writes only the numbers it moved, by more than 1e-9 mm or degrees, so two moves along
different axes made apart both stay and open no item. The three angles only
mean something together, so a turn of a part or a body writes all three. A
picked sketch plane and the offset from it are two writes, each leaving the
other alone. Accept leaves out what ends as it was, a number with the
expression it had. The writer alone
decides what moved: applying the change sets exactly what it holds.

Some changes write several fields as a whole, also those their writer left
alone: the three angles of a turn, a sketch pattern, a polygon, the round
profile of a Sweep and the end of a fillet's changing radius, the
placement of a part as Ground stores it, and what older builds wrote: all
parameters a placed part sets (before version 24 of the Assembly module), the
whole placement of a part (before version 21 of the Assembly module), of a
Move step (before version 72 of the Part module) or a reference image and
the plane of a sketch with its offset (both before version 73). A field
written so competes for nothing when it stores what its writer had, which is
the value of the newest write that was its input, else the one the last entry
of format version 1 left, else the one its object was made with. A number written so over an expression competes for nothing
either, since the expression stays. One case is left: the write went over a
change its writer had not seen, and the field still holds what it put back.
Then the two compete, and the item names the write as put back. Alex turns
Leg 20° about X while Robin turns it 30° about Z. With Robin's turn later in
the log the angle about X is 0 again, and one item for Rotate X offers
20 deg and 0 deg.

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
stored, so an expression that reads a parameter and a literal that give the
same number still compete, while 36 mm typed as text or dragged is one
value. Two identical values never compete (1.1A): both entries stay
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
data that no longer exists open no item (section 15, point 9), and undoing the
deletion brings the item back. Project wide data gets no items. Nor does a
field the shown data works out from others, whatever was stored in it: the
place of a part that hangs on a joint (`branches.md` section 6). The writes
stay, so the item opens once the joint is gone, also long after the merge.

A later ordinary edit does not close an item, even one made after seeing
both sides (1.2A). It changes the value, and the item shows the original
alternatives and the new current value until someone chooses.

Choices. A choice is one entry holding one `Resolve`: the keys of the item
it settles and the value it keeps. It is in the scope an ordinary change of
the field's data goes into (`ProjectView::home_of`): that data's own, and
for a render setup, which no tab undoes, the scope of its document's primary
data (section 14). For the material library, which belongs to no document,
it is the scope of the tab the choice is made in. Keep
writes the current value again, taking an alternative writes its value,
and a new value writes that value. A choice applies only to the item as
the open branch shows it when the user confirms: the same branch, the
same competing writes and the same current value. When an entry that
arrived since the review showed the item changed any of them, the choice
is stale and writes nothing, and the review shows the item as it is now.
So:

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
- Keep never writes back a value that arrived while the review was open.
- The choices of a merge review are written in the order they were made,
  each once its item is open. A choice that changes which fields an object
  has can open an item, whose choice comes after it.
- A choice outlives the import it settled: once the import is undone, the
  choice is still a write of its value on the branch, and the value the
  import replaced does not come back.

A switch of the type of a pattern of placed parts (`SetKind`,
`saved-format.md` section 11) is one write of its type and of the number of
the new type, not of its count and axis. So one user's `Circular` and
another's `Count` or `Axis` both stand in either order, unless the dialog
wrote its own `SetCount` or `SetAxis` after the switch, which competes like
any write. A `Spacing` typed apart from a switch to `Circular`, or a
`Count` typed apart from a switch to `Holes`, leaves nothing behind in
either order. A switch shows every copy again, so a copy
left out apart from it stays out only when the switch applies first, and
neither opens an item.

A choice gives the field what the chosen branch had. What that branch set after
a switch goes along with it as further transactions of the same entry: the
`Spacing` or `Angle` typed for the new type of a pattern, or chosen for it in
an earlier review, and the copies it left out since, or the end radius of a
fillet that changes along its edges. So does a number typed after any other
setting that brought it, such as the depth of an extent, when the step does not
hold that number. In a drawing so does what came with the model of a view and
the places on a paper, where a choice made before for one of those fields can
stay (`branches.md` section 6).

The plan's exceptions to field writes (a deleted step wins over an edit
to it, constraints and joints whose target is gone, a sketch solved
again after unseen edits, two documents with one path, renames of one
parameter) are repairs (section 16) and are not part of these items.

## 7. Undo and Redo

- Undo stays per session and scope (plan decision 23). An import is one
  unit in the project scope of the session that wrote it, a fork is in
  the scope `forks` and the branch's line in the branch list's scope
  (section 5).
- A session resumed after a switch keeps its walk: Undo and Redo on a
  branch reach what was written on it before the switch, in their order,
  and never a change of another branch, since each branch has its own
  session. Edits on another branch never clear its Redo. A merge made
  before a switch stays an Undo step of the resumed session. After the
  project closes and opens again, every branch starts a new session with
  nothing to undo.
- What an Undo reaches is decided by the walk of its own session, so it
  never touches another session's entries. On a branch that imports the
  session, it counts once the import's history includes it (section 4).
- A choice undoes with its value. Undoing the first use of data created
  on first use leaves the data (section 14). User state is never undone.

## 8. User state

User state (the camera, sections, shown and hidden steps and parts,
collapsed folders, the open branch) is
per user and outside every undo history, as today
(`saved-format.md` section 6).

- A user state entry has `seen` like any entry and is exposed the same
  way, so an editor's travels with the log to every peer (section 15,
  point 2). A viewer of a live session writes none: what they turn, cut
  and hide is kept beside the log, applied to their own view after
  everything below, and in no history any `seen` reaches (`sessions.md`
  section 3).
- It is never undone, takes no undo slot and clears no redo
  (`user_state_takes_no_undo_slot_clears_no_redo_and_never_competes`).
- A viewer's user state is the module's `apply` of every user state
  change written as `local`, then of every change of the viewer, each in
  key order (plan decision 19). Every entry of a build before user ids is
  `local`, so each user starts from the cameras, sections and hidden
  parts saved before the upgrade, and the user's own changes act on that
  state: hiding one more part keeps the old hidden ones, and showing a
  part an old build hid, setting a step back to its default or removing
  an old section works for that user alone. This stores nothing.
- It applies wherever a route covers it, whatever the walk: on its own
  branch, and on a branch that imports it through the history the import
  took, as today's visibility does (section 15, point 6)
  (`an_import_brings_the_user_state_its_history_took`). User state of
  project wide data shows on every branch.
- It never competes: two user state writes to one field apply in key
  order and open no item.
- The user state seeded on a duplicate (10.3A) is written beside the
  `DuplicateDocument` and is not copied by it.

## 9. Duplicate

Duplicate is one change, `DuplicateDocument { source, branch, taken,
document, path, data }`, written in the project scope of the session
(10.2C, stored form in `saved-format.md` section 14.8):

- `taken`: the heads of the writer's history when duplicating. `data`:
  for every data with a random id the source document holds, the fresh
  id of its copy, chosen once by the writer. `document` and `path` are
  the copy's fresh document id and its path.
- Data with an id fixed by its purpose and the source document as its
  owner, such as the render setup, is not in `data`: its copy takes the id
  fixed for the same purpose with the copy as its owner (section 14),
  the id every peer derives when it first uses that data of the copy. So
  a view saved on the copy later, also offline and on another peer,
  lands in the one render setup the copy holds (`duplicate.md` section
  6.3).
- Applying it reads the source document on `branch` at the history of
  `taken`. When the source is missing there, `data` lacks one of its data
  with a random id or names one with a fixed id, nothing is created and
  the change is reported. Otherwise each data is copied under its new
  id, owned by the new document, a reference to a data of the copy is
  remapped to the copy and any other reference is kept, and the document
  is created with the mapped primary and the data in their order.
- The copy never follows the live source: a later source Undo, a deleted
  source, an entry arriving later with a lower clock and an import of the
  source undone later all leave it as it was.
- An entry waits for the history it took (section 3), so a copy is never
  built from a partial source.
- Undo removes the copy, Redo brings it back under the same ids. A copy
  received twice is one copy. Two peers duplicating one source make two
  copies even under one path, the later numbered (section 16).
- A copy of a copy reads the first copy at its own `taken`, which reaches
  strictly earlier histories.

## 10. Entries written before these fields

- No user file holds an import, a branch other than Main or a
  `Checkpoint` (Before format version 2). Old entries replay exactly as today: the walk of
  each session over the whole history, user state wherever its session
  shows, read by every viewer as the `local` baseline (section 8).
- The upgrade checks, on the device that upgrades, that every old session
  starts with its `NewSession` at its lowest clock and goes on at
  consecutive clocks. A file failing it still opens and upgrades, the
  report names its sessions once, and the device keeps working on it,
  since a load exposes its own log without the receive rules. Only
  sharing is held back: other peers hold the entries after the gap aside
  and report them as waiting (section 3). No build wrote such a file
  (Before format version 2), and the format 1 API no longer can (`merge_remote` ends the
  session it merged into).
- An old entry is exposed only with the entries before it in its session
  (section 3).
- No review item is derived from an old entry, and no order of keys is
  read as a writer having seen another entry.
- An old `MergeBranch`, which only test logs hold, replays as today: it
  routes its source below its clock, with the source's walk over the
  whole history. Nothing else here refers to it.
- The baseline projects pass the upgrade check, and replayed by these
  rules give, at five clocks each, the same documents, names, data, every
  transaction applied to each data and the user's state as the replay of
  format version 1. Random logs of version 1 entries with branches,
  `MergeBranch` and replica unions give the same data as that replay on
  every branch and at four clocks.

## 11. Between two packets

A peer works on what it holds while a delivery is still arriving, so a
user can act after any packet. Whatever the user does then, once the rest
has arrived:

- What it wrote converges: a peer receiving everything in another order
  ends the same.
- A write stays effective on its branch and either shows or is an
  alternative of an open item, unless its data is gone by then (open
  point 9) or an old write with a higher key replaced it (section 15, point 8).
- A child shows exactly what its source showed when it was forked, and
  the history it took holds the source's own fork (section 5).
- An import keeps every entry it showed when written effective, unless
  that entry's own session undid it later and the Undo reached the branch
  (1.3A). An entry its source showed only through an import that the
  importing session had undone on its own branch stays out, also when it
  comes in again through another branch, since a session counts once, at
  its furthest position (1.3A).
- Keep writes the value the field showed when the user chose, or is
  stale and writes nothing (section 6).
- A copy and a pin keep the fields their writer saw.
- Data with a fixed id is one data per purpose and owner on every shown
  branch, at the id derived for it (section 14): the library a material
  creates, the render setup a saved view creates, also on a copy, and
  the library of a guest that joined the peer and wrote before anything
  arrived. After every packet the branch list names only shown branches.

`every_action_between_packets_converges_and_loses_nothing` checks this
on the random histories of section 12, on 60 seeds: after every packet
of every delivery they make, it takes each action on a copy of the
receiving peer (a write on the open branch and on another shown branch,
a child of each, an import, Keep in a review opened before the packet and
in one opened after it, a duplicate, a pin, a material, a saved view on a
document or a copy, and a guest joining the peer and using a material
before anything arrives), delivers everything the peers hold to that copy
in a random order and in random packets, and compares. That is 758 peer
states and 6371 actions, 27 of them stale choices, and 23 entries that
imports took from their source without showing them, as the import rule
above says. The run takes about 45 seconds natively.

These hold for entries written by the rules. Entries of a faulty writer
that start one session twice, or that add an entry inside the past of a
session, end the same on every peer. An entry added inside the past of a
session stays out of every import, pin or copy that took the session
before it, since a history is what its heads reach (section 15, point 5),
while two starts of one session can change what an earlier import showed.

## 12. Worked examples

Each starts from Extrude 1 at 5 mm on Main on three peers A, B and C, each
with a session on Main. Branches Detail and Review start with a fork from
Main. The tests named are in `crates/project/tests/history_semantics/`.

1. Sequential. A writes 8 mm at (10,A). B receives it and writes 12 mm at
   (11,B). C, in every order of the two: 12 mm and no item. C receiving
   B's entry first holds it aside and shows 5 mm until A's arrives
   (`an_edit_made_after_seeing_another_wins_without_review_in_every_order`).
2. Concurrent. As 1, but B has not received A's entry and writes at
   (14,B): 12 mm and one item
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
23. Duplicate. Part at 8 mm is duplicated. The source undoes to 5 mm, an
    older offline entry of the source arrives, the source is deleted, a
    peer receives everything in reverse: the copy shows 8 mm throughout
    (`a_copy_stays_through_source_undo_a_late_lower_key_and_deletion`).
24. More copies. A copy of a copy keeps 9 mm after the first copy is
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
25. Old entries with a gap. A, an old build, writes (0,A) its session,
    (1,A) the part, (2,A) 5 mm, (3,A) 8 mm and (4,A) the width. B receives
    all but (3,A): (4,A) waits, B shows 5 mm, then pins, duplicates and
    forks Detail. When (3,A) arrives B shows 8 mm and the width, and the
    pin, the copy and Detail stay at 5 mm without the width. An old
    session without its `NewSession` waits whole, and every order of the
    five entries exposes only whole prefixes and ends the same
    (`an_old_entry_waits_for_the_entries_before_it_in_its_session`,
    `an_old_session_waits_whole_for_its_first_entry`,
    `every_order_of_old_entries_exposes_only_whole_session_prefixes`).
26. Old copies. The file of 25 is copied twice and each copy edited by an
    old build, then two of them upgrade and sync: no item. A then writes
    7 mm without the third copy's old 20 mm, which arrives later: no item
    (`old_copies_edited_apart_and_upgraded_raise_no_item`).
27. Today's logs. The baselines and random logs of today's crate replay
    as today, and the list read holds every baseline of format version 1
    in the folder (section 10; `real_projects_replay_as_today`,
    `logs_written_before_the_new_fields_replay_as_today`,
    `every_baseline_is_read`).
28. Receive checks. A merge, a pin and a duplicate of B taking A's 8 mm,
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
29. A choice outlives its import. Main 12 mm from B, Detail 8 mm from A,
    Main imports Detail and C takes 8 mm. B undoes the import: Main 8 mm,
    no item (`a_choice_outlives_withdrawing_the_import_it_settled`).
30. The `local` baseline. An old build saves a camera, hides part p,
    shows step s1 against its default and adds section x, and the install
    gets its user id A with the upgrade: A and B see all four. A moves the
    camera: A sees its own, B the old one. A hides q: A sees p and q
    hidden, B only p. A shows p, sets s1 back to its default and removes
    x: A sees none of the three, B all of them
    (`user_state_an_old_build_wrote_is_a_baseline_for_every_viewer`,
    `a_first_new_hide_keeps_the_parts_an_old_build_hid`,
    `what_an_old_build_hid_or_set_can_be_undone_by_each_user`).

31. Resumed sessions. A sets 720 mm on Main, forks Tall and sets its top
    to 48 mm, and switches back: Undo takes back 720 mm, Redo brings it
    back, Tall keeps its top, and the resumed session wrote no second
    start and had seen the top. On Tall, Undo reaches only the top. An
    Undo on Main, edits on Tall and a switch back leave Main's Redo. A
    merge of Tall made before a visit to Tall is still undone on Main
    after it. After the project is reopened, Undo has nothing to take
    back. B's 12 mm, received while A was on Tall, was seen by A's next
    entry on Main: no item. Every order and every packet split of A's six
    entries on the two branches gives the same peer
    (`switching_back_resumes_the_branch_session_with_its_undo_and_redo`,
    `edits_on_another_branch_leave_the_redo_of_this_one`,
    `a_merge_made_before_a_switch_stays_in_the_resumed_session`,
    `closing_the_project_ends_every_session`,
    `what_arrived_while_a_session_was_parked_is_seen_when_it_resumes`,
    `one_peer_s_parked_and_resumed_sessions_land_the_same_in_every_delivery_order`).
32. A session started twice. A faulty writer starts session S on Main at
    (20,S) and on Tall at (22,S), neither start having seen the other,
    and writes 9 mm at (23,S) naming the second. In every order and every
    packet split S is on Main, Main shows 9 mm, Tall 5 mm, and (22,S) is
    reported once. A start at (21,S) that had seen (20,S) declares nothing
    either (`two_starts_of_one_session_declare_it_by_the_lower_key_in_every_order`,
    `a_restart_of_a_session_that_saw_its_first_start_declares_nothing`).
33. A branch before its fork. C holds Detail's session start but not its
    fork: C shows only Main. With the fork C shows Detail at 5 mm, and a
    child of Detail holds the part. A child, a pin and a copy a faulty
    writer took from Detail at a history without its fork are refused,
    whether the fork arrived first or not
    (`a_branch_shows_once_its_fork_arrives`).
34. A stale choice. C's review shows the item of example 2, then A's
    10 mm arrives: Keep is stale and writes nothing, Main shows 10 mm, and
    Keep on the item as it shows now writes 10 mm. B undoing 12 mm, or C
    opening another branch, makes a choice stale too
    (`a_choice_for_an_item_changed_since_the_review_showed_it_is_stale`).
35. Hostile lists. A's session on Detail skips clocks. A merge, a pin and
    a copy whose `taken` names a key in that gap are refused, also when a
    faulty writer's entry at that key arrives first, and the view stays.
    Random entries whose `seen` and `taken` name held keys, keys in gaps,
    sessions no one started and future clocks, with any payload, never
    make a peer panic, and three orders end with the same peer,
    refusals and waiting entries
    (`a_taken_naming_a_key_in_a_gap_of_a_session_is_refused_in_either_order`,
    `hostile_entries_never_panic_and_end_the_same_in_every_order`).
36. First use on two peers. A assigns Steel, B assigns PLA, both offline
    without a library. C receives B first. All end with one library, two
    definitions and both assignments. Undoing A's assignment leaves both
    definitions and B's assignment
    (`first_use_on_two_peers_gives_one_library_with_both_definitions`).
37. PLA on both sides: one library, one PLA, no item. Two different
    densities compete. Creating the library again keeps it, creating it
    as other data is refused. A copy of the project keeps using its
    library, also when it first uses it on a branch forked before the
    library existed and merges that branch back
    (`one_built_in_material_on_two_peers_is_one_definition`,
    `creating_data_at_a_fixed_id_keeps_its_contents_and_refuses_another_kind`,
    `a_copy_of_a_project_keeps_its_library`,
    `a_copy_using_a_library_first_on_a_branch_forked_before_it_keeps_one_library`).
38. Branches. A creates Detail and B creates Review offline: Main, Detail
    and Review each show one list with both. A's next project Undo on
    Detail after undoing its edit leaves Detail as forked. A's open branch
    is Detail and B's is Main on every branch, after A's Undo too
    (`the_branch_list_shows_every_branch_on_every_branch`,
    `the_fork_is_outside_the_undo_of_its_branch`,
    `the_open_branch_is_user_state_of_each_user_on_every_branch`).
39. An empty project copied. A creates the project, which is saved with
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
40. New project ids. A copy under the new id Q of a project whose log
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
41. Examples. Two users' examples made from the bundled old log get their
    own libraries. A copy of one user's example keeps that example's
    (`two_examples_from_one_bundled_log_get_their_own_roots`).
42. A guest of a copy. A's project records the root P and holds Steel in
    its library. Its copy under the new id Q is the host H. G joins H,
    and before anything arrives G creates a part and uses PLA, and H uses
    ABS: G's first entry records P, and after they meet one library holds
    Steel, PLA and ABS
    (`a_guest_joining_a_copy_under_a_new_id_uses_the_hosts_library`).
43. The render setup of a copy. A saves the view front on Part and
    duplicates Part: the copy holds one render setup, at the id fixed for
    the copy, with front. A saves top and B saves side on the copy
    offline: A writes only the view, and every peer ends with that one
    setup holding all three views. A copy made before its source had a
    render setup gets one on its first view, also when A and B save their
    first views on the copy offline, and its tab's Undo takes back the
    view and keeps the setup. A duplicate whose map names the source's
    render setup, or lacks a data with a random id, creates nothing and
    is reported
    (`a_duplicate_s_render_setup_takes_the_id_derived_for_the_copy`,
    `the_first_views_of_a_copy_on_two_peers_offline_make_one_render_setup`,
    `a_duplicate_mapping_fixed_id_data_is_incomplete`).

`random_histories_converge_in_every_delivery_order` runs 200 seeds and
`random_histories_converge_on_a_thousand_seeds` (ignored, run by `cargo
make verify-all`) 1000. Four in ten seeds start from a file an old build
wrote, with copies edited apart by old builds and upgraded peers that
received part of it, three in ten from an empty project copied and
joined, each peer writing its first entries, materials and branches
before they meet, and one in ten from a copy under a new project id with
two guests, one using a material and saving a view before anything
arrives. Each seed then writes 60 random actions on three peers (edits,
expressions, additive edits, Undo and Redo in both scopes, branch
switches that park and resume sessions, forks, closing and reopening the
project, imports with old reviews, choices on any shown branch,
duplicates, pins, materials, saved views, user state) with random deliveries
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
holds what its entries had seen, and every shown branch shows one
library, one branch list naming every branch a session was opened on and
one render setup per document, at its derived id. The run
prints how often it drew imports, imports taking a nested import, routes
of one session disagreeing (1.3A), choices and choices made apart, old
entries and old entries waiting for their session, empty projects
copied, copies under a new id with guests, roots recorded apart, forged
entries, user state, the pins and copies, the branch lists and the
render setups checked, and
fails when one falls below its share of the seeds. A failure prints its
seed. Section 11 runs every action between the packets of these
deliveries.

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
  atomically"). Data with an id fixed by its owner takes the id fixed for
  the copy, so the map holds only data with random ids (`duplicate.md`
  section 6.3).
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
  a field of the viewer covering the same field of `local` (section 8).
- A `taken` lies inside its writer's history (section 2), so receiving
  refuses one that does not, as it refuses a clock below the history
  (`plan-foundations.md`, step 29: "clock bounds"; `history.md`: "Every
  nested edge points to earlier captured inputs").

## 14. Data created on first use and the branch list

Data that belongs to a purpose and not to an edit (the material library,
the branch list, the project info, a document's render setup) has a fixed
id.

- The fixed id is derived from the root of the project, the owner and
  the purpose, so all writers derive the same id without looking in a
  view first (section 15, point 11): a UUID version 5 of one Hinagata
  namespace and the bytes of root, owner and purpose, each purpose tied
  to one module and one kind of owner (`saved-format.md` section 14.6).
  Data with a fixed id exists in no file of version 1, so no old id has
  to be found.
- The root is recorded once by each session that finds none: its
  `NewSession` records the project id of the writer's project when the
  writer's history holds no `NewSession` recording one. A guest records
  the root its host gave it on joining instead (section 3), so a guest
  of a copy made under a new id records the root that copy's log holds.
  The root of a history is the id its recording entries hold.
- Every recording entry a peer can hold holds the same id, since entries
  pass only within one project id (section 3). A new project is saved
  with an empty log, and its copies, its exports, its second devices and
  a guest joining before the first edit each record the id they share.
  Copies of a file an old build wrote, edited apart by old builds and
  upgraded apart, record the same id too. Should a log hold two ids,
  which breaks that rule, the lowest recording entry by key decides, the
  same on every peer in every order of arrival
  (`a_log_holding_two_roots_derives_from_the_lowest_in_every_order`).
  An entry's fixed ids are judged, and a copy's derived, under the root
  of that entry's own history, which no later arrival moves, so no order
  of arrival refuses an entry another order takes
  (`a_second_root_arriving_first_refuses_nothing_the_other_order_takes`).
- A copy under a new project id (the example, the local copy of refused
  work, `as_new_project`) keeps the root its log holds, so its fixed ids
  still name the data it holds, and never exchanges entries with its
  source (section 3). Made from a log that holds no root yet (an empty
  or old log), it records its own id. So every user's example, made from
  the bundled old log, has its own root, and a copy of one user's example
  shares that example's. Once the bundled log is saved again by a build
  with these fields it holds a root, and every user's example shares it,
  which is harmless for projects that never exchange entries.
- Duplicate (section 9) copies a document inside the same project, so
  the copy shares the project's root. Data with a fixed id owned by the
  source, such as its render setup, is copied to the id fixed for the
  same purpose with the copy as its owner, never to an id the map names.
  That is the id every peer derives when it first uses the copy's data
  of that purpose, so the copy holds one render setup however many peers
  save a view on it, also offline (`duplicate.md` section 6.3).
- Copying between projects is deferred. When it comes it finds data with
  a fixed id by its purpose and owner, not by its id, and anything that
  holds several projects (a host, a server, a cache across the library)
  keys data by project id and data id.
- Creating it is a change `EnsureData { id, module, owner, purpose }`.
  When the data exists with the same module, owner and purpose, the
  change does nothing and keeps what it holds. When it exists as other
  data, the change applies nothing and is reported, and receiving refuses
  an `EnsureData` whose id is not the one derived for it, or whose module
  or owner does not fit its purpose. Otherwise it creates the
  data empty and joins it to its owner once.
- The Undo of a merge takes back the creation the merge brought, and
  replay skips a change of data that is missing. So a writer who adds a
  material, a thread or a view writes `EnsureData` again unless the branch
  keeps one (`Project::keeps_data`): one written on it, or one the branch
  it was made from kept at the fork. A material always comes with it, in
  its own entry. A thread and a view need it once per merge that made the
  data, an entry of about 400 bytes of JSON. A body that takes a material
  only a merge brought, in the Material dialog or by a choice in a review,
  adds that material again too, with the values it has, and so does the
  copy of a document for the materials its bodies name, also a copy into
  another project. A deleted one is added and deleted in one entry, except
  in the dialog, which lists it again. Someone who may not write the
  library adds none
  (`a_guest_with_a_branch_of_their_own_keeps_all_of_it_when_main_undoes_the_merge`).
  A batch of an assistant is one entry without a scope, which its session
  never undoes and whose Revert leaves added materials in place, so the next
  batch counts a material it added as kept (`Project::keeps_with`).
  Whatever the order of writes, merges, Undo and Redo on two devices, what
  was added on a branch shows there
  (`what_was_added_on_a_branch_stays_there_in_random_histories`).
  Replay did not change, so older builds read these entries, and a log an
  older build wrote shows what it showed before. What an older
  build writes after such a merge still goes with its Undo
  (`undoing_a_merge_keeps_what_was_written_after_it`,
  `undoing_a_merge_keeps_what_another_device_wrote_at_the_same_time`,
  `undoing_a_merge_keeps_what_a_branch_made_from_it_brings_later`,
  `comments_and_views_create_their_data_again_once_after_a_merge`).
- A document's render setup holds its saved views. Saving a view on a
  document whose render setup the branch lacks creates it first, in the
  setup's scope, and the view, like a choice for it, is an entry in the
  scope of the document's primary data, which its tab undoes.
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

The branch list is project wide data of the Branches module (section 15,
point 13, stored form in `saved-format.md` section 14.9):

- Its module declares its data project wide. Every branch shows the same
  project wide data, built from the active entries and the user state of
  every session in `H`, whatever its branch, in key order. Writes to it
  on a branch's own route are not applied a second time.
- Creating a branch adds a line, the branch's name with its parent, in
  the branch list's scope, after the fork (section 5, section 15, point
  12). The
  line names the fork in its `seen`, so a list never names a branch its
  peer does not show yet. Two peers creating branches offline end with
  one list holding both.
- Deleting a branch takes it off the list and leaves its entries in the
  log. The deletion holds while its writer's history had every change made
  on the branch: its edits, Undos, Redos and imports, but no session
  start and no user state. A change a deletion had not seen, made apart or
  later, lists the branch again with its name, so nobody's work leaves
  the list unseen. A deletion is itself a change on the branch its writer
  has open, so two peers that each delete the branch the other has open
  keep both, and the list never empties.
- The branch a user has open is that user's state of the branch list, so
  every branch shows each user's open branch, and it is never undone.

## 15. Settled points

The open points of step 16a, settled by the lead's decisions on the format
review of 2026-12-20, which the owner delegated (1A and 2A of that day).
Points 1 to 5 and 11 to 13 shape the stored bytes, 6 to 10 store nothing
and change only how entries replay. None of them can change for a log
written by format version 2. Each names the pick and the alternative
left.

1. Old entries proven complete: an old entry waits for the one a clock
   below it in its session, the upgrade reports a file whose old sessions
   skip clocks and opens it, and only its sharing is held back. Stores
   nothing. Left: a count of entries per old session on the first version
   2 entry, which would make such files shareable.
2. User state in the history: user state records `seen` like any entry,
   and what a user sees is every `local` change, then its own, applied in
   key order. An editor's travels with the log, a viewer's is no entry at
   all (section 8). Left: no `seen` on user state, and a viewer's user
   state as entries never sent, which the viewer's first edit as an editor
   would name and the host never receive.
3. The form of `seen`: the heads of the writer's history, a short list
   per entry. Left: one position per session ever seen.
4. What a pin and a duplicate record as `taken`: the writer's whole
   history, as heads. Left: only the positions of the sessions reaching
   the source branch.
5. One session written in two places: every entry names its session's
   previous entry in `seen`, also when another head reaches it, and a
   history is the entries its heads reach, so an entry added inside the
   past of a session stays out of what was taken before it. Of two starts
   of one session the lower key declares it and the other is reported.
   Stores one key more on an entry whose writer received, since its own
   previous entry, an entry that had seen it. Left: heads alone and one
   position per session, where a late entry inside a session's past
   changes what an earlier import, pin or copy showed.
6. User state across imports: it applies wherever a route covers it, as
   today's visibility does. Left: only on the branch it was written on.
7. A refused entry: it is refused alone, kept beside the log as a key and
   a hash and reported once, and entries naming it wait. Left: refusing the whole delivery.
8. Old writes and new writes: old writes never compete, with old or new
   ones (example 26). Left: an old write competes with a new write whose
   history does not hold it.
9. Competing writes to deleted data: no item until the deletion is
   undone, and the edits are lost edits (section 16). Left: an item with
   no current value.
10. Redo of an import after a refresh: the furthest position decides, so
    the Redo brings back only what the refresh left (example 14). Left: a
    redone import brings back exactly what it took until the next
    refresh. This departs from the owner's draft, which also says "Redo
    restores exactly its original inputs", and is one of the two picks
    that can never change once files exist.
11. The root of fixed ids: each session that finds no root in its
    history records the project id in its `NewSession`, entries pass only
    between peers of one project id, and a guest takes the host's id and
    root first (section 3). Stores one id on those session starts. Left: a
    first entry written when a project is created, or a random lineage
    id. This is the other pick that can never change once files exist.
12. Undoing the creation of a branch: the fork is in the forks scope and
    the branch's line in the branch list's scope, neither undone by a
    tab, and removing a branch is its own action (step 26). Left: the fork
    in the project scope, an Undo of it deleting the branch.
13. The branch list and the open branch: project wide data with a fixed
    id, a line per branch, and the open branch as user state on it.
    Left: a payload of its own for creating a branch and the open branch
    in the file body.

## 16. Repairs

Where two writers who had not seen each other's entries would leave a result
that depends on which key is higher, a repair makes it the same in both key
orders where it can and says what it changed (plan step 22, the merge table
of the plan). Repairs act only on entries that record `seen`, so a log
written before them replays as it did (decision 17), and the baselines,
the replay check and `every_change` stay as they were. A rule acts at
build time where it can: the replay keeps every edit and the build skips
what no longer has a target.

What the keys may still decide is listed at the end of this section.
Everything else ends the same whoever holds the higher key.

An entry names what it edits as its writer knew it. "Apart" below means
that the writer of an entry had not used the other one (section 6,
Input).

What is gone wins over an edit of it:

- An edit of a step, a sketch point, curve or constraint has no effect once
  what it edits is gone, in both key orders. With the edit lower, it applies
  and the deletion removes it. With the edit higher, it finds nothing and
  changes nothing.
- Some transactions add what they set when it is missing: a sketch
  pattern, a polygon, a sketch fillet. One written apart from an entry that
  removed its object applies as written, and once its whole entry applied
  the object is removed again as its deletion would do it, with the points
  and constraints it came with. The other changes of the entry stay. So a
  sketch session that changed a fillet the other side deleted keeps its
  curves and loses the fillet, in both key orders. The removal can be a
  deletion of the object, or of something it is made of, as a pattern goes
  with its last source. One made again since under the same id is another
  object, which such an entry leaves as it is.
- Take control on one side keeps the curves and constraints it left, whoever
  has the higher key. An edit of the polygon or fillet written apart applies
  before it: a polygon given 8 sides apart ends as 8 plain sides held by the
  constraints Take control added, a fillet given another radius as a plain
  arc of that radius. What the writer of Take control did since stays so in
  both key orders: points they moved or fixed stay where they put them,
  circles keep the radius they set, and curves, constraints, fillets and
  patterns they added or deleted stay so. A point counts as moved from
  1e-12 mm on, below which a solve writes no move. An edit that can't apply
  any more has no effect.
- A fillet also goes, and leaves its arc as a plain curve, once a curve it
  trims is deleted. An edit of the fillet written apart is a lost edit then.
  The arc still takes a radius it sets, and the arc and its other constraints
  stay. A deletion of the fillet written apart takes the arc and the
  constraints the fillet made, in both key orders, as somebody asked for them
  to go and nobody to keep them. It does the same when the other side took
  control of the fillet and deleted its arc: the corner is sharp again.
- A deletion wins over Take control in both key orders: the polygon or fillet
  goes with its curves, and what was set on it before Take control in the
  same history is lost with it.
- Undo of what made an object wins over edits of others built on it, until
  Redo brings it back: a value set on a parameter whose creation is undone
  adds no parameter, a count set on such a pattern adds no pattern.
- A curve or constraint added on or moved to a point or curve that went
  apart (also a projected point, which goes with its projection) goes too,
  once its whole entry applied, as the deletion takes what is on it. The
  other changes of the entry stay. This holds for whatever is missing in the
  sketch once an entry written apart removed something from it, or set a
  pattern, polygon or fillet, which can remove what it had made. What was
  missing for the writer too, with nothing of that apart, stays as written.
- Undo of a step another writer edited or built on: the edits have no
  effect until Redo brings the step back, and steps added on it stay
  and fail to build as a step with a missing input does.

Names of parameters:

- A parameter is told by the entry that made it, not by its name. An entry
  that sets, renames or deletes a name, or types it in an expression, means
  the parameters its writer knew by that name, which follows from the entries
  they had alone.
- So an entry written apart from a rename reaches the parameter under its new
  name: a value it sets, a delete and every use in an expression it types.
  With a deletion that put a value where the parameter was used, an
  expression typed apart gets that value too.
  A sketch dimension typed so takes the value, and its sketch stays where the
  deletion settled it (`saved-format.md` section 13).
- A deletion that put no value there, which the app writes for a parameter
  that does not evaluate, leaves the name in the uses its writer had seen.
  They mean the next parameter of that name. In a use typed apart from the
  deletion, or of a parameter whose creation is undone, the name gets a `?`
  behind it (`w?`). It fails to evaluate and means no parameter, also none
  added later. The field says "The parameter w is gone. Type a value or
  another parameter." The other names in the text go on following renames and
  deletions.
- An expression that following a rename or a deletion would make longer than
  64 KiB, and longer than it was typed, reads all the names it follows as
  gone instead (`saved-format.md` section 11). Where the `?` make it too
  long as well, a `?` alone stands for each.
- A value or name given to a parameter that is gone has no effect. So has a
  rename or a deletion of a name no parameter had for its writer.
- A value set under a name its writer knew no parameter by makes a new one,
  also under a name they freed by a rename or a delete. Edits written apart
  that name the old one still mean the old one.
- A name belongs to one parameter at a time, the first in key order to get
  it. A rename has an effect only while the parameter has the name its
  writer knew and no other one has the new name.
- Two renames of one parameter written apart: the lower key renames it, the
  other has no effect. What a writer then does under the name their rename
  did not get goes to the parameter they renamed. Two equal renames lose
  nothing.
- After an Undo of a rename, what others did under the new name goes to the
  parameter under its old name.

Parameters added apart under one name:

- They are one parameter while all of them have that name. The table has it
  once, with the value of the highest key, and different values open an item.
- A rename or a deletion reaches only those its writer had seen. The others
  stay under the name, with their own values and their own uses, in both key
  orders. Alex adds `gap` = 10 and deletes it, Robin adds `gap` = 5 apart and
  types it as a depth: `gap` = 5 stays and the depth is 5. Had Alex renamed
  it to `g`, both would stay, `g` with Alex's uses and `gap` with Robin's. A
  deletion whose writer had seen both takes both.
- A writer who had seen both means both, under whatever names they have by
  then: a value they set goes to both and a deletion takes both.
- An expression they type means the one whose value they saw, which is the one
  set last in what they had. When that one is renamed, the text follows it.
  When it is deleted, the text gets what the deletion left, so the part keeps
  its shape. It never goes over to the other one. Alex adds `gap` = 10, Robin
  adds `gap` = 5 apart, and Carl, who has both and sees 5, types `gap` as a
  depth. Robin renames theirs to `r` apart: the depth is `r` and 5. When the
  value they saw had gone to both, the text keeps the name while one of the
  two has it, else it means the one added later that is still there.

A new parameter whose name another one has by then:

- It gets the next free name, with a `NameNumbered` report. Everything its
  writer did with it, before and after, goes to it under that name, also the
  uses in expressions. Robin adds `width` = 7 and types it as a depth, apart
  from Alex who renamed `h` to `width`: Robin's is `width_2`, and the depth is
  `width_2` and 7. This is no lost edit.
- A name is followed by `_2`. One that ends in `_` and a number counts on
  from it: `width_2` gives `width_3`. Only a number from 0 up to the largest
  of 64 bits, written without leading zeros, counts: `d_007` gives `d_007_2`.
  The result is always a name an expression reads: it has a `_`, which no
  unit has, and expressions have no functions.
- A name is taken when a parameter of the part has it once every effective
  entry with a lower key applied. The first one in the count that is not
  taken is the next free one. A name that is only typed in an expression is
  not taken. How or when entries arrived has no part in it.
- So a number another writer took by then is skipped. Who adds `width_2`
  apart with a higher key, while Robin's got that name, gets `width_3`.
- Two parameters added apart under one name that both need a number are one
  parameter under one number.
- A writer who had seen `width_2` and sets, renames, deletes or types it means
  that parameter, as with any other name.
- The number is no edit of its own. After an Undo of what took `width`,
  Robin's parameter has the name `width`, as Robin gave it, with the values,
  uses and deletions others wrote under `width_2`. A name others gave it since
  stays. Redo gives it `width_2` again.
- After an Undo and a Redo of the add it has the same number on every peer.
  Who adds `width_2` in between gets the next one.

Places in the tree:

- A step inserted or moved before a step that was deleted or moved apart goes
  where that step was, before the one that followed it. A step moved there
  that already followed it stays, or goes back there when it was moved since.
- Once a writer moved a step themselves, its place is where they put it, also
  when the step was deleted apart.
- Steps that go to one such place stand there in key order, and a step put
  before the one that followed it, by its name, stands after them.
- When the step it goes before is missing since its creation was undone, it
  goes to the end.

Lost edits. Every edit that has no effect by these rules is a lost edit
(`Project::lost_edits`): the branch, the data, the entry, what it edits as the
module names it (`{"step": id}`, `{"step": id, "sketch": id}`,
`{"parameter": name}`, `{"before": id}` for the step it goes before, or the
data itself), and the entry that removed it, or none when it was missing as
the edit applied. One missing as its creation was undone names the undone
entry too. They are sorted by entry, data and object.

- A deletion whose writer had seen the edit removes it without a lost edit,
  also when somebody else removed the same thing apart.
- An Undo of what the edit was made on lists it only when somebody else
  undid it. Undone in the edit's own session, or by the same user after
  seeing the edit on the branch they undid it on, it was taken back and is
  not listed. So one writer alone on one branch has no lost edits, and one
  who edits a step on Tall and undoes it on Main has one after the merge.
- An edit whose own entry also removes what it edits is not listed. A curve
  that goes with a point the same writer deletes later, a fillet that goes
  with a curve it trims, or a constraint that goes with its fillet, is not told
  apart from one the other side took, so an edit of it can be listed.
- An edit that follows a rename or a place is not lost. A rename without
  effect is, under the name its writer typed.
- An edit written apart from Take control is not lost, since it applies before
  it. One of a fillet that went with a curve it trims is.
- A module names what its transactions edit, set, add, remove and release,
  tells what they do to a name, finds the next name and follows a rename with
  `EditsObjects`. The merge
  review of step 26 shows them.

Sketches solved apart:

- Each edit of a sketch stores the positions its solve gave. When an entry
  changes a sketch and its writer had other edits of that sketch than the
  branch applies before it, the positions need not fit what is there, and
  replay marks the sketch. Another edit is one the writer had not used, or one they
  had used that is undone. The walk solves a marked sketch from its stored
  positions and shows the result, or the reason on the step when there is
  none (`saved-format.md` section 8).
- An edit of a sketch here is every change a solve reads or whose result it
  places: a point, curve, constraint, dimension, pattern, polygon, fillet or
  offset added, set, moved or removed, and the expression of a dimension or
  of a pattern. The plane of the sketch, the place of a dimension's label and
  whether a curve is construction are not.
- A deletion of a parameter puts its value into the sketches that use it, so
  it counts as an edit of each sketch whose positions it stored. It also
  counts against any other deletion, and against an expression written apart
  that used the parameter, for the sketches that use what it deletes.
- A new value of a parameter needs no mark. A sketch that uses a parameter,
  also through others, is solved by the walk anyway.
- Undoing one of the two entries takes the mark away, unless a later edit in
  effect was made with that entry there. An edit after both does not take it
  away. The positions it stores are where the next solve starts and ends.

Places of documents and folders:

- An entry names a path as its writer knew it. A folder moved or renamed
  apart takes along what the entry creates, copies, moves, renames or deletes
  inside it.
- Two documents given one path apart, by a create, a rename, a move, a
  Duplicate or a move of a folder around them, both stay: the later one in
  key order gets a number after its name as a copy does (`/Plate (2)`), with a
  `NameTaken` report. A name that ends in a number counts on from it, up to
  the largest of 64 bits, after which it gets a number of its own. A move of
  a folder settles the documents it moves in the order of their ids. Two
  folders given one path become one.
- A document without a name, which only a broken peer writes, is named
  `Untitled`. Receiving refuses its entry (`saved-format.md` 14.11).
- A document created or moved into a folder the other side deleted, also
  inside a folder that moved there, shows in the folder that held the deleted
  one for the writer of the deletion, with a `FolderDeleted` report, and the
  folder does not come back. In the other key order, the deletion moves the
  documents still in it to the same place, with the same report. A folder made
  in or at such a folder, or moved there, is gone, with a `FolderGone` report
  in both key orders.
- A folder deleted and renamed apart is gone under both names, with a
  `FolderGone` report for the rename. A rename that comes after the deletion
  moves nothing, also when a new folder has the old name by then.
- Once a writer moved or deleted a folder that an entry apart had moved, its
  old path means a new folder in what they do next.
- Where a folder deleted apart had become one with another folder, what the
  deletion's writer had seen in that other folder stays there, and so does
  what others put there by following an entry this writer had.
- A folder the other side deleted and made again counts as deleted for a
  writer who had seen neither: a document they put there goes to the parent.
  Only a writer who had seen the deletion means a new folder.
- Two folders moved apart into each other: the lower key moves, the other
  move has no effect, with a `FolderIntoItself` report.

No rule of this section concerns an entry whose writer had every entry the
replay read before it, so such an entry extends the last view. Every other
one replays the branch from the newest snapshot below it, and so does one
that places a document or a folder. What a peer shows then never depends on
the order entries arrived in.

What the keys still decide:

- Which of two values set apart in one field shows until someone chooses
  (section 6), which of two names one object, one parameter or one folder
  gets (a folder takes the higher key's), and which of two places or folders
  one step or document gets.
- Which of two parameters keeps a name both were given and which gets the
  number, and which of two documents does.
- Which of two values stands where a parameter was used that both sides
  deleted, each with another value: the lower key's.
- The order of steps put at one place in the tree, and of parameters in the
  table.
- Which of two folders moved apart into each other moves.
- The order in which a sketch lists what both writers added to it.
- Whether a curve drawn on a corner of a polygon stays when the other side
  deleted the polygon. With the lower key it keeps the corner as a plain
  point, with the higher key it is a lost edit.
- Whether a point nothing uses stays in the sketch, such as the far end of a
  line drawn on a copy of a pattern that went, or the center of a fillet the
  other side deleted while it became a chamfer.
- Where geometry stands that the constraints of a sketch leave free, when
  both writers moved it: the solve starts from the positions of the higher
  key. A hexagon one side dragged while the other took control of it stays a
  regular hexagon in both key orders and can end with another size in each.
- Whether a constraint on a side of a polygon stays or is a lost edit, when a
  second writer gave the polygon too few sides for it and a third enough, all
  apart.
- Which id a parameter has that was added apart under one name: the one of the
  lowest key among those that are there. An Assembly that overrides it by the
  other id builds with the part's own value (Open work).
- What an expression means whose writer knew no parameter by a name in it. The
  name stays as typed and means the parameter that has it. The app writes no
  such expression.

Derived conflicts: the review items of section 6 come from the fields a
module declares (`FieldWrites`). The modeling module declares each number of
a step and each sketch dimension, typed as a number or as an expression, the
plane of a sketch, its offset, the numbers of its patterns, the sides of its
polygons and the radius of a circle without a dimension, a step's other
settings one field per kind of change, the direction a dimension between two
points runs, its name and suppression, the expression of each parameter and the units. A further set
of edges of a fillet has fields of its own. Adding or removing one is none,
and an edit of a set removed apart from it is lost like one of a deleted
step (section 16). A module can tell that a change alters a part of another
field (`touches`): the second size, the sides and the flip of a chamfer
compete with making it equal again, the end radius of a fillet with taking
the change along its edges away. The assembly module declares each number of
a placement, a joint or a
pattern of placed parts the same way, the other settings of the three, each
place such a pattern leaves out, the steps of an exploded view as one field,
its trail lines, the names of all these and of inline parts, and the
parameters. The drawing module declares each setting of a sheet, a view, a
dimension, a note and a parts list, and names a field by its object and a
word. The value of its field is the change that sets it. Two of those set
apart open an item, alike on every peer.
A change that sets no field is on the list of
`crates/modules/tests/review_entries.rs`, which fails for any other one a
review can not name, read or write.
A field is named as it is named now, so a parameter keeps its item through a
rename, and a field of what is gone has none. A module that does not name its
objects tells that by having no value for the field. Names given to bodies apart
open no item, the higher key shows. Where the points of a sketch lie is no
field either: a point dragged apart opens no item, and the sketch is solved
again.

## Open work

- The Materials module, the Render setup, the Drawing module, the Assembly
  module and the modeling module have the field writes (`saved-format.md`
  sections 14.17, 15 and 16), and the last two name what their edits touch
  (section 16). `crates/modules/tests/registry.rs` lists every module without
  one of the two hooks, each with the reason. For a drawing the merge review
  finds the changes of something deleted by comparing the states of the merge,
  so those outside a merge are not listed. The Assembly
  and the Annotations remap the references of a copy, no module has taken
  histories yet, and only the branch list and the project info are project
  wide. Each hook lands with the module that needs it.
- Assemblies have no repairs for the names of their parameters yet. A value
  set on a parameter the other side deleted or renamed adds it again when its
  key is higher, and such a rename does not reach expressions typed apart,
  also those of inline parts. A joint on a removed part shows its own error.
- An Assembly overrides a parameter of a placed part by its id. Two added
  apart under one name are one parameter with the id of the lower key, so an
  override by the other id is ignored and the instance builds with the part's
  value. Nothing says so yet. The hooks of the Assembly have to follow the id.
- The merge review shows every item, lost edits and the reports of moved and
  numbered documents and parameters among them (`branches.md` section 6).
  The review of what a merge left open on one branch lists only its fields.
- A step moved to two places in the tree apart opens no item. It stands
  where the higher key put it.
- The review lists the angles of a turn one by one. When Main turns a part
  20° about X and Tall turns it 30° about Z, the later turn stands and Rotate
  X offers 20 deg, but choosing it gives 20° about X with 30° about Z, a pose
  nobody made. One item for the whole rotation would offer the two turns.
- A history row is a clock in `Project::create_view_at`, not the full key
  section 5 names, so a row at (14, B) also holds (14, C).
  `Project::read_only_at` takes the full key.
- A loaded file is not checked for a `taken` below its merge's clock
  (receiving refuses one, a load never refuses). Routes through such a
  merge still end, though the merge may be decided twice.
