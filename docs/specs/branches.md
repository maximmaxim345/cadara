# Branches and the merge review

Status: agreed (step 25 of the foundations plan). The owner agreed to the
picks of the open points on 2026-12-23, and the sections below state them.
Step 26 builds it in parts: everything but the count in the title box
(section 7) and `Show merge` (section 2) is built. What the parts left
open look like now is under "Today".

Scope: branches of a project as History shows them, previewing a branch,
switching the project to it, starting a branch from any point, merging one
branch into another and the review of a merge, with the items it leaves
to settle. The timeline, its marks and what an earlier state allows are in
`history.md`.

Builds on: `history.md`, drafts and Undo (`steps.md`), per user state and
the recovery file (`saved-format.md` sections 6 and 7), inline parts and
loops (`document-kinds.md` section 3), picks repaired after a change
(`naming.md`), the material library (`materials.md`, a draft), screen
sizes and touch (`ux-core.md` sections 1 and 5).

The owner decided on 2026-12-18:
- Choosing a branch in History: "Preview it, then use Switch project to
  change all tabs of this project." (4.1A) The button now names the branch,
  for example `Switch to Tall`.
- After creating a branch from a point: "Create and switch." (4.2A)
- Comparing two branches with their merged result: "Toggle between three
  states in one viewport with the same camera." (4.3A)
- Two branches that set the same thing to the identical input need no
  review, and both changes stay (1.1A). Two different inputs need an
  explicit choice, also to keep the value the merge gave, and a later
  ordinary edit of that field doesn't settle it (1.2A). A source Undo that
  a later merge takes in removes the change, even where another merged
  branch still carries it (1.3A).

The approved plan adds: a branch is a named line of work inside the
project file, a new branch starts from the whole project at a point, the
list of branches is the same from every branch, the branch a user has
open is theirs alone, one window shows one branch of a project, open
drafts and their undo stay with their branch, Undo stays per session, a
merge never blocks and the user keeps working with unresolved items, and
a merge keeps today's rule (both sides apply in log order, and where both
set the same thing the later position wins) with frozen history, repair
rules and the review (decisions 15, 16 and 21 to 23, steps 16a and 24).
The history rules of step 16a (`history-semantics.md`, pull request 392)
add that a merge is one step of the project's Undo and that a choice in
the review is a change of the data holding its field, which outlives an
Undo of the merge. The owner's review of pull request 374 on 2026-12-19
keeps the source frozen while the review is open (section 5).

## Today

- The project holds its branches: `Project::create_branch_at`,
  `branches`, `switch_branch` and `merge_branch_at`
  (`crates/project/src/branches.rs`, `crates/project/src/lib.rs`). A
  name is needed and unique ignoring case, and a fork or a merge whose
  history lies outside the writer's log or lacks the source branch is
  refused before anything is written. The list names each branch's
  author, the user whose session wrote its fork.
- Two peers that create branches with the same name ignoring case at the
  same time keep both: each peer checks the name only against the branches
  it holds. Every peer lists them in the order of their forks (the fork's
  clock, then its session), so the list is the same everywhere, and a
  later create of that name is refused. The debug driver's `branch:switch`
  and `branch:merge` take the first of them, and a rename (section 2)
  tells them apart.
- Switching parks the session and the open drafts of the branch left and
  resumes those of the branch opened (section 8). `Switch to Tall` and
  `Create and switch` in History reach it: every tab of the project is
  made again from the branch, a tab
  whose data the branch lacks closes and comes back on switching back, and
  each tab keeps the camera it had (section 3), while a tab that opens
  fresh on the branch takes the camera last saved there. A switch to the
  branch already open does nothing. A project opens on the branch its user
  last had open.
- A switch, also the one after creating a branch, saves the project and
  its drafts first. When that fails, it doesn't happen and no branch is
  made: the project stays on its branch with every draft open and shows
  that saving failed. Saving is tried again on its own, and once it works
  the error goes and the user can switch.
- A tab that edits a part in place goes back to its Assembly in a switch,
  with the Assembly's camera. An open draft stays with the part on the
  branch left.
- Renaming a project or moving it to another collection keeps the
  drafts of every branch and the tabs a switch closed.
- The Projects page shows every project on the user's open branch, with
  the edit times and thumbnails of that branch and a pencil mark for a
  draft on any branch (section 1). A thumbnail the branch never drew shows
  the placeholder until the tab or the project page shows its document.
- The bottom row of History has the branch menu, `Switch to Tall`,
  `Create branch from here`, `Review merge into Main…`, which opens the merge
  review (section 6), and `Resolve 1 conflict`, which opens the items left to
  review (section 7). The count in the title box and `Show merge`, with the
  three states of a past merge, are not built.
- Undo of the project's own changes (scope `None`) is reached only on the
  Projects page while it shows the project (`route_undo_redo`,
  `crates/cadara/src/undo.rs`). A tab's Undo steps its own data.
- A merge takes the source as its writer had it, and a change arriving
  later with an earlier time waits for the next merge
  (`history-semantics.md` section 4). Where both sides set the same field
  of a part apart, a review item records it (`history-semantics.md`
  section 6), and the repairs of the merge table settle deleted targets
  and documents that would share a path or sit in a deleted folder
  (`history-semantics.md` section 16). The merge review lists both. An item
  left open stays in the project, and `Resolve 1 conflict` in History leads back
  to it.
- A kept draft in the recovery file names its document and data, and
  since format version 2 the branch it was made on, Main for a draft an
  older build kept (`crates/storage/src/recovery.rs`, `saved-format.md`
  section 14.13).

## 1. What a branch is

- A branch is a named line of work of the whole project: every document,
  folder and inline part, never one document alone. It lives in the
  project and travels with it, in `Export project…` too.
- Every project starts with one branch, named `Main`.
- A branch has its name, who made it, and the branch and point it started
  from. Every branch shows in the list on every branch, also one started
  from another branch.
- One window shows one branch of a project: all its tabs show the same
  branch. Which branch is open is the user's own, like the camera: another
  user opening the project stays on theirs.
- The Projects page shows each project as on the user's open branch: its
  documents, folders, thumbnails and edit times. The pencil mark of a kept
  draft shows for a draft on any branch, and for one on another branch its
  tip names the branch.
- Outside History the open branch shows in the title box's small line
  ("Assembly · Tall") and in the tab's tip, once the project has two
  branches.
- Undo stays per tab and per session (`steps.md`, Undo), so it reaches
  only changes made on the open branch. Each branch keeps its own open
  drafts with their undo, and switching back to a branch while the
  project stays open resumes Undo and Redo of the changes made on it
  (plan step 24, section 8).
- The branch menu renames and deletes branches (section 2).

## 2. Branches in History

```
 ┌───────────────────────────────────────────────────────────────────────────────┐
 │ Tall · Top · Thickness 24 to 48 mm                      [‹] [›] Return to     │
 │ Alex · 18 Dec, 10:14 · Change 9 of 12                              latest     │
 │ Preview only. The active branch is Main.                                      │
 │ Main   ──●──○──┬──────●──────────────○──────────■──                           │
 │ Tall           ╰───◆──────┃─────────○───────────╯                             │
 │ [Tall ▾] [Switch to Tall] [Create branch from here] [Review merge into Main…] │
 └───────────────────────────────────────────────────────────────────────────────┘
```

- The timeline of `history.md` gets a bottom row in every project, with
  `Create branch from here` (section 4) and the legend at its right end, moved
  there from the right of the top row (`history.md` section 2) and still
  hidden on Phone. So a project with only `Main` starts its first branch
  the way it starts every other. Once the project has more than one
  branch, the row holds the branch menu, `Switch to Tall` while another
  branch shows, `Create branch from here` and `Review merge into Main…`, in
  this order at every size.
- The last button counts unresolved conflicts on the open branch, for
  example `Resolve 1 conflict` or `Resolve 2 conflicts`. It also appears
  when two people change the same field on one branch (section 7).
- The branch menu (`Main ▾`) lists every branch with its name, who made it
  and "open" on the open one. Picking one selects its newest point. Below the list `Merge Tall into
  Main…`, while another branch than the open one shows, `Rename Tall` and
  `Delete Tall` act on the branch the timeline shows, so none needs a
  menu inside the menu, which a finger can't open. The first opens the
  merge review like `Review merge into Main…` in the row, which lies outside the row
  of a Phone until it is scrolled. The open branch can't be
  deleted, `Main` or another: its `Delete` is greyed with "Switch to
  another branch first." Where the window has no room for every branch the
  list scrolls, and the entries below it stay.
- A name too long for its row or button is cut at its end, and resting on the
  row shows all of it. A name that begins with the name of who made the branch
  and a colon, as the ideas of an assistant do (`mcp.md`), loses that part
  first: `Assistant D6D4-0EB8: round base` reads `…round base`. The buttons
  show a short idea in full, and scroll sideways where that needs more room.
- `Rename` opens a dialog like that of `Create branch from here` with the name
  selected for typing and follows its rule for names (section 4): not
  empty, and none another branch has, ignoring case. It is no step of
  Undo. The heading takes at most two lines. The field holds the whole name.
- `Delete` asks first: "Delete the branch Tall?", "Deleting this branch also
  deletes its drafts. Changes already merged into other branches stay there.",
  `Cancel` and `Delete`. A long name moves the question from the heading
  into the text, which scrolls above the buttons. The drafts kept on the branch end with it, and its name is
  free again. Its entries stay in the project, so a merge it took part in
  stays as it is and its mark keeps the branch's name. It is no step of
  Undo.
- Nobody's work leaves the list unseen: a change made on the branch that
  the deletion hadn't seen, in another window or on another device, brings
  the branch back (`history-semantics.md` section 14). The drafts this
  window kept on it are dropped at once, so it comes back without them.
- Two windows showing one project each keep the branch they have open
  when the other switches, and learn of a new, renamed or deleted branch
  when they save after the other did (`saved-format.md` section 12). A
  window whose open branch the other deleted goes to the branch it started
  from, else the first of the list, and its notice adds "Tall was deleted
  there, so the project shows Main now." When saving fails the window can't
  leave it, and the notice says that it still shows Tall. A branch the user
  starts from Tall in that moment starts from Tall all the same, and the
  notice names the new branch instead of Main.
- A draft of this window brings a branch the other window deleted back,
  also without any other change on it: "Tall was deleted there, and stays
  since this window has an open draft on it.", or "keeps a draft on it."
  when Tall isn't the open branch. When another branch took the name since,
  Tall gets the next free number: "and stays as Tall 2 since". A switch takes
  in what the other window saved before it leaves the branch, so the draft
  left there counts too, and so does one made on a deleted branch that a
  failed save kept open ("Tall was deleted in another window, and stays").
- With a draft, open or kept, a window also looks for what another one saved
  before it lets the project go (its last tab closes) or closes, even when
  it has nothing to save itself. In the browser it looks when the project
  goes, a page that closes has no time for it.
- The window that deleted Tall says when it is back: "Tall is back, since
  another window has a draft on it. Delete it there.", or "Tall is back,
  since another window changed it." In the browser it can't see the other
  tab's drafts and always says the second.
- Limit: when the app crashes, or the page closes in the browser, after
  another window deleted the branch and before this one took that in, the
  draft doesn't come back. The next open says "A step dialog kept from last
  time could not reopen because its branch was deleted." For that notice a
  window takes only drafts it made or ended itself out of the recovery file
  (`saved-format.md` section 7), so it also shows once for a draft from an
  earlier run whose branch was deleted here.
- History opens at the present of the open branch, even if another branch
  has a newer change. A project with one branch shows a single line. With
  two or more, every branch has a named row on the same timeline. The
  open branch comes first, its name in the accent color. The rest follow
  in menu order. Four rows show at once, three on an upright Phone and
  two on one held sideways. Scroll for the others.
- Pick a branch name to see its latest version, or a mark to see that
  change. The arrows, Home and End follow the chosen branch back through
  its parents and forward again. For example, going back from Tall to
  the change on Main where Tall started, then forward, returns to Tall.
  Picking a mark on Main explicitly makes the arrows follow Main instead.
- The branch menu, switch and merge actions refer to the row under preview.
  `Create branch from here` always starts from the change being previewed, even
  when the arrows lead back to a different branch.
- A branch's row starts with the mark of its start (a black diamond),
  joined by a curve to the point of its parent's row it came from, and a
  merge (a square) joins the last point it took of its source to its mark
  on its destination. If the source changed after the review opened,
  the line still starts at the last change in the review. Earlier changes
  stay on the parent's row.
  The parent's line has no mark of the start, since nothing changed on it.
  A start shows in the timeline of every document that existed at it,
  since a branch starts from the whole project. A merge is black where it
  changed the document and grey where it changed only what the document
  uses, and the selected mark is blue as `history.md` sets it.
- The mark of a start reads "Started Tall from Main".
- Selecting any point of any row works as in `history.md`: the tab shows
  the whole project at that point, read only.
- A merge shows in a document's timeline when it brought a change to the
  document or to a part or assembly it uses, and reads "Merged Tall into
  Main" with what it brought: one change by its own words ("Merged Tall
  into Main · Leg · Length 680 to 900 mm"), more as "· 3 changes". The
  changes it brought have no marks of their own on the destination. An
  Undo of it reads "Undo merge of Tall". Merges that
  touched nothing of it don't show, like other changes outside it.
- A document that doesn't exist at the selected point of a branch (made
  later, or deleted there) shows an empty view with "Table doesn't exist
  at this point of Tall." over it, without the panels, the tools greyed and
  their keys off. A drag across this row continues to the next one.
  `Create branch from here` works there too, since a branch is of the whole project.
- The merge mark's description offers `Show merge`, which opens the review
  of that merge read only with the three states as they were.

## 3. Previewing and switching

- A point of another branch is a preview: the other tabs stay on the open
  branch, the description starts with the branch's name ("Tall · Added
  Datum 3"), History's tag does too ("Read only · Tall · 18 Dec"), and
  under the top row a line reads "Preview only. The active branch is
  Main."
- While the preview shows another branch, the bottom row names
  the branch in `Switch to Tall`. The merge button names the open branch
  that would receive the changes, as in `Review merge into Main…`.
  Switching asks for confirmation in an opaque box in the middle at every
  size like the Delete confirmation (`ux-core.md` section 5.2): "Switch
  Workshop to Tall?", "All tabs in this project switch to the latest version of
  Tall. Your drafts stay on Main.", `Cancel` and `Switch branch`. The
  sentence about drafts shows only while the open branch has one. Enter
  confirms it and the question before a deletion, Esc cancels. `Open branch`
  on a comment asks the same (`comments.md` section 5.8).
- Switching moves every tab of this project to the branch's newest state,
  even when an earlier point was selected. Tabs of other projects stay as
  they are. The tab leaves History and can edit.
- A tab whose document or inline part exists on the branch stays open on
  it, with the camera it had. A tab whose data doesn't exist there closes
  and comes back when the user switches back, and the Projects tab shows
  the project when no tab remains.
- Open drafts never end on a switch: switching away leaves each draft on
  its branch, and switching back shows it again with its dialog, values,
  picks and undo. A quit keeps them too, and each comes back on its
  branch after a restart (`saved-format.md` section 7). Only Accept
  (Finish for a sketch) or Cancel end a draft (`steps.md`).
- A switch waits for the project and its drafts to be saved, and doesn't
  happen when saving fails: "The project stays on this branch, since
  saving it failed." with the reason.
- Shown and hidden steps, parts and sections are the ones last saved on
  the branch, since per user state belongs to the branch it was saved on
  (`saved-format.md` section 6). The camera isn't: a tab keeps the one it
  had.
- `Return to latest` in a preview of another branch returns to the present
  of the open branch, and Esc too (`history.md` section 1).
- Looking at a branch never needs the right to edit it. Once sessions
  with roles arrive (plan decision 24), a branch the user can't edit
  opens read only after a switch too, with the tools of History.

## 4. Create branch from here

- `Create branch from here` in the bottom row starts a branch at the selected
  point, of the open branch or a previewed one, `Present` included. In a
  project with only `Main` it is how the first branch starts.
- The branch starts from the whole project at that point. At a
  document's newest mark it leaves out the later changes of other
  documents, which `Present` holds (`history.md` section 2): Bracket's
  newest mark gives a branch without the Shaft created after it,
  `Present` one with Shaft.
- Its dialog says what it copies: "The new branch starts with the whole project
  "Workshop" as it was on Main at 16 Dec, 10:38. Your drafts stay on Main.", the last
  sentence only while the open branch has a draft. A `Branch name`
  field holds a free name ("Variant 1"), selected for typing, above
  `Cancel` and `Create and switch`. The dialog follows the timeline: at
  another point it names that one. At `Present` it reads "The new branch
  starts with the whole project "Workshop" as it is now on Main."
- The new branch looks as the preview did: the steps, parts and sketches
  its maker has hidden or shown on the branch it starts from and their
  sections go along as they are now, also from an older point, where the
  preview shows them too. A Section made inside History stays there
  (`history.md` section 6). From then on each branch keeps its own (section
  3).
- An empty name, or one another branch has (ignoring case), is refused
  under the field with "Enter a name no other branch of this project
  has.", and the dialog and the selected point stay.
- `Create and switch` makes the branch from the whole project exactly as
  the preview showed it: a change arriving later with an earlier time
  (from another device, once projects sync) never enters it. Then the
  project switches to it as in section 3, and the tab shows its present,
  ready to edit. The next change goes onto the new branch. The fork
  names the branch it starts from and the history of the selected point
  (`saved-format.md` section 14.4).
- Open drafts stay on the branch they were made on.
- Creating a branch is no step of Undo. Deleting the branch removes it
  (section 2).
- Once sessions with roles arrive (plan decision 24), `Create branch from here`
  needs the right to make a branch and is greyed with the reason
  otherwise.

## 5. Merging

- `Review merge into Main…` in the bottom row and `Merge Tall into Main…` in the
  branch menu, while the preview shows another branch, open the merge
  review of that branch into the open branch, never into another one: merging into another branch means switching to
  it first. It compares the newest state of both, whatever point of the
  source is selected. While the source has nothing the open branch lacks
  both are greyed with "Main already has all changes from Tall."
- A merge always completes: every change of both branches is kept,
  applied in log order change by change, and where both branches set the
  same field the change later in the log wins. The plan's repairs are the
  exceptions (plan, merge examples): a deleted step stays deleted and an
  edit of it has no effect, a constraint or joint whose target the other
  branch removed is skipped, the first rename of a parameter holds when
  the second can't find its old name, two documents with one name in one
  folder both stay, and a document made in a folder the other branch
  deleted shows in that folder's parent. Nothing in the merge stops for a
  choice. The review shows what needs a look.
- What it takes is frozen: the source exactly as the review showed it.
  Changes made on the source after that wait for the next merge, also when
  they arrive later with an earlier time. Such a late change shows on the
  source's row after the merge's line, with "Not merged into Main yet" in
  its description.
- If the open branch changes while the review is open (an edit in another
  tab), the review updates its result and its items and says "Main
  changed. Check the new result before merging." The source
  stays as it was taken. A choice stays while its field has the same
  competing inputs, also when the value the result uses changed, and is
  given back otherwise. Changes on other branches, the source among them,
  leave the review as it is. A renamed branch shows its new name.
- When another tab deletes the source, the review closes with "Tall was
  deleted. The review closed without merging into Main." History stays
  open. When another tab switches the project, the review closes with
  History, and its tab says so once it shows: "The review closed because the project
  switched branches. Nothing was merged."
- A merge changes only the branch it merges into. The source stays as it
  was and can go on and be merged again: the next merge brings what
  changed since, including Undo. A change the source undid since the last
  merge is removed from the destination by the next merge, even when
  another branch merged into it earlier still carries that change (1.3A).
- A merge is one step of the project's Undo, and the choices made in its
  review are changes of their own (section 8).

## 6. The merge review

```
 ┌ Merge Tall into Main ──────────────────┐
 │ [   Main   |   Tall   |  *Result*  ]   │
 │ Tall brings 4 changes to Leg and Table.│
 │ Your choices apply to Main when you    │
 │ merge. If you leave a conflict         │
 │ unresolved, the merged design uses the │
 │ value shown here. You can change it    │
 │ later in History.                      │
 │ Leg                                    │
 │  Extrude 1 · Depth                     │
 │  Both branches changed this. The       │
 │  result uses 900 mm.                   │
 │  [ Main 720 mm ]  [ Tall 900 mm ]      │
 │ Table                                  │
 │  Leg 3 to Top                          │
 │  Snap 1 was found by its position,     │
 │  check it.                             │
 │ Checking models (2 of 5).              │
 ├──────────────┬─────────────────────────┤
 │    Cancel    │   Merge (1 open)        │
 └──────────────┴─────────────────────────┘
```

- The review is a dialog of the tab, placed like every dialog
  (`ux-core.md` section 5). Its title names the direction, "Merge Tall
  into Main", for as long as it is open. It takes at most two lines, with
  the full title at the end of the list for long names. It takes the place of the
  timeline, whose arrows and `Return to latest` would move a point the view
  doesn't show. A press on `Review merge into Main…` closes the workspace's open tool.
  A tool opened from the toolbar, such as Section or Measure, works on the
  shown state and hides the review until it closes.
- `Main`, `Tall` and `Result` (the branches' names and `Result`) switch
  the one view between the open branch before the merge, the source and
  the proposed result. The camera and the selection stay as they are, so a
  difference shows in place. It opens on `Result`. A tag at the top left
  of the view, in the place of History's tag (`history.md` section 5),
  names what shows: "Main before merge", "Tall", "Result preview".
- Each of the three builds like any model. While one hasn't landed, its
  tag names the model on screen and what is on its way ("Tall · Building
  Result preview", or "Tall · Result preview did not build") and the build
  notice shows, and a state that fails shows its step errors, never the
  model of another state under its name.
- Under the three buttons one sentence says how much the merge brings:
  "Tall brings 4 changes to Leg and Table." It scrolls with the list, which
  ends at a hairline under the buttons. When there are fields to choose,
  the dialog says "Your choices apply to Main when you merge. If you leave
  a conflict unresolved, the merged design uses the value shown here. You
  can change it later in History." With no items it says "No items to
  review."
- On the desktop a thread works the merge out. On the web the page does it,
  the merge in one frame and the list in the next. Meanwhile the view keeps
  the point it showed, `Merge` is greyed, and after 0.3 s the line above the
  footer reads "Preparing merge preview…". For two branches with 200 changes
  each, measured as WebAssembly on a server, the merge took 41 ms and the
  list 23 ms, and on 3,000 older changes 131 ms and 83 ms.
  When it fails: "Could not preview the merge. Nothing was merged.", with
  `Try again`.
- The models are checked after that, one at a time and the shown document
  first: "Checking models (2 of 5)." What they tell joins the list in one
  go when the last one is checked. `Merge` works meanwhile. A model whose
  build was stopped or crashed is named: "Table did not build, so problems
  in it may be missing here."
- Items, grouped by document, with the documents that use a changed one
  further down included (an Assembly placing a changed part), and a group
  `Materials` for the project's material library once it exists
  (`materials.md` lists which library changes show), before the
  documents. Pressing an item there selects nothing:
  - A field both branches set to different inputs, neither having seen
    the other's: "Both branches changed this. The result uses 900 mm.",
    with one button per input, each with its unit. Two expressions that
    give the same value still differ. Two identical inputs are no item:
    both changes stay in History, and undoing one keeps the other's
    value.
  - A change of something the other branch deleted: "Fillet 2 was
    deleted on Main, so this change has no effect." A new name or folder of
    a deleted document counts as well.
  - A constraint, joint, motion link, pattern or other reference whose
    target the other branch removed (a lost anchor), skipped in the result.
  - A placement of a part, an inline part or an assembly the other branch
    deleted, under the name it has on its branch: "Peg was deleted on Main,
    so this placement shows nothing." The merge keeps its row, which then
    reads as in `assembly.md`. It shows at once, before the models are
    checked.
  - A view of a drawing that shows something the other branch deleted, at
    once too: "Peg was deleted on Main, so this view shows nothing." It is
    named like its row in the Sheets panel, in a drawing of several sheets
    with its sheet ("Front on Sheet 2"). A side view and a section are
    listed only when the view they belong to isn't. More than three such
    views of one drawing are one item under the name of the drawing: "6 views
    show nothing, since Peg was deleted on Main." It counts the side views
    and sections too. The merge keeps the views (`drawings.md`).
  - Something of a drawing the other branch deleted, under its name: "Front was
    deleted on Main, so the dimension added to it on Tall is gone." Any other
    change of it or of what lies on it reads "Front was deleted on Main, so the
    changes made to it on Tall have no effect." All changes one branch made on
    one deleted view or sheet are one item, also another place for the sheet.
    The numbers an export saves for a parts list are no change.
  - A view one branch turned to Iso while the other added a side view or a
    section to it, as an Iso view has neither (`drawings.md`). The first of
    the two changes stays. "Front was turned to Iso on Main. An Iso view has
    no side views or sections, so the one added on Tall is gone." Or: "A side
    view or section was added to Front on Tall. An Iso view has none, so
    turning it to Iso on Main has no effect."
  - A change the other branch built on and then undid: its edits of the
    undone objects have no effect, and steps it added on them show step
    errors.
  - A pick repaired in the result (`naming.md`), worded as the Joints
    panel words a repaired snap (`document-kinds.md` section 5): "Snap 1
    was found by its position, check it." The axis of a pattern reads the
    same way: "Direction was found by its position, check it."
  - An error the result has and neither branch had, of a step, a joint, a
    motion link, a pattern or a placed part, worded as its row says it. One
    of a flexible assembly names the joint or motion link that its positions
    no longer fit.
  - A parameter, a document or a folder both branches renamed, and the name
    that holds: "Both branches renamed Bracket. The result names it Leg."
  - A document or folder both branches moved to different folders, and where
    it is: "Both branches moved Bracket. The result has it in Frames." Of a
    folder renamed on one branch and moved on the other only the later change
    holds, which is told the same way.
  - Two documents with one name in one folder: the one later in the log
    shows as "Bracket (2)".
  - A document whose folder the other branch deleted, now in the folder's
    parent.
  - A loop of assemblies placing each other (`document-kinds.md`, The
    loop check).
  - A sketch solved again because both branches changed it, when the
    solve fails.
- A number is one field however it was typed: 720 mm on one side and
  `width / 2` on the other compete, and the item names both, "720 mm" and
  "width / 2 = 360 mm". The kind of an extent (Blind, Symmetric, To face) is
  a field of its own beside its depth. A setting reads as its dialog names
  it, "Symmetric" or "Subtract", and an input no words fit, such as another
  set of edges, reads "As on Tall".
- The numbers of a placement are fields of their own. A drag stores only
  those it moved: Leg dragged along X on Main and along Y on Tall keeps both
  and gives no item. A turn stores all three angles, and those it left alone
  compete for nothing: Leg turned about X on Main and about Z on Tall gives
  one item, for the angle the later turn put back to where its branch had it:
  "Main changed this, and a later change on Tall put it back. The result uses
  0 deg."
- The place of a part that joints hold gives no item, since the result works
  it out from the joints. This holds for each part that hangs on another one
  by a joint, straight or through others. A grounded part, a part without a
  joint and, of jointed parts that hang on nothing grounded, the one the
  others hang on lie where somebody put them and still ask. So do the two
  parts of a joint in a loop whose number is a formula, since their stored
  places tell which way the loop folds. Deleting the joint later, also long
  after the merge, opens the items of two places set apart before.
  Known limit: which parts hang is told from the joints of the result without
  building it, so a joint that fails counts as one that holds. Two places set
  apart for its part then give no item and the later one holds, and where the
  joint failed on a branch already, its failure is no item either.
- Each parameter a placed part sets for itself is a field of its own, under
  its name in the part and with its unit: `length` of Arm 2 set to 100 mm on
  Main and 110 mm on Wide is one item, "Arm 2 · length", and `thick` set on
  one branch beside `length` on the other gives none and keeps both. A reset
  against a value reads "120 mm, as in Arm". This holds too for branches
  edited in a version before 24 of the Assembly module, which stored all
  parameters of a part at once. Such a change made later takes back what it
  did not have, so `length` set on Main alone asks as well: "Main changed
  this, and a later change on Wide put it back."
- A sketch has fields for its dimensions, its plane and the offset of that,
  the numbers of its patterns, the sides of a polygon, the diameter of a
  circle without a dimension and the direction of a dimension between two
  points (Aligned, Horizontal, Vertical). Where a point lies is no field: a
  point dragged on both branches gives no item.
- A drawing has its projection angle, its length unit and what its dialogs
  set as fields: the name, paper, orientation, scale and each text of the
  title block of a sheet, each setting of a view, the measurement, position,
  decimals, tolerance and text of a dimension, and the text and position of a
  note and a parts list, with the place of each number around the view. "Front
  · Scale" with "2:1" and "1:2", or "Dimension in Front · Tolerance" with
  "±0.1 mm" and "H7". The names carry the sheet where the drawing has several.
  Choosing the model of a view brings the exploded view, the parts left out and
  the numbers of the parts list that its branch set for it. What was chosen for
  one of them before stays, except an exploded view of the other model: "You
  chose Wide, but the result uses Apart." Another paper moves everything on its
  sheet, so a view the other branch dragged gives an item for its position.
  Choosing a paper puts everything where its branch had it, and what that branch
  never placed at the same share of the paper, also over a position chosen
  before, which its item says. Iso can't be chosen for a view that has a side
  view or a section in the result.
- A pattern of placed parts has its Type, Parts, Direction or Axis, Count,
  Spacing or Angle, its name and each copy it leaves out as fields. An
  exploded view has its Steps, Trail lines and name. Its steps are one
  field, as every edit writes the whole list: two branches that changed them
  give one item, "1 step: 40 mm" and "2 steps: 40 mm, 25 mm", and the branch
  not chosen loses its steps. More than three steps read as their number.
- Choosing the Type of a pattern brings what its branch set for that type:
  Circular with the 180 degrees typed after the switch or chosen in an earlier
  review, and the copies left out since. A copy left out on one branch and a
  type switched on the other give no item: the later change decides, and a
  switch shows every copy again.
- A chamfer made equal on one branch and given another second size, other
  sides or a flip on the other is one item, Chamfer type. An end radius
  typed on one branch and taken away on the other is one too, Change along
  the edge.
- A change of a further set of edges that the other branch removed tells
  "Set 2 of Fillet 1 was deleted on Tall, so this change has no effect."
- Only a field needs a choice. Everything else tells what happened, says
  so in full sentences and does not count as left open. Edits of one
  deleted object on one branch are one item, and a deleted document stands
  for everything edited inside it.
- Errors, repaired picks, loops and sketches that don't solve come from
  building the documents both branches had a part in, themselves or through
  what they place. One that shows on either branch too is no item. The
  items the changes alone tell show at once, the others once the models are
  built.
- An item the open branch had before the merge is not listed again. It
  stays among those of section 7.
- Items keep their order: by document, fields first, then by the name of
  their object. What arrived first has no part in it, so everybody sees the
  same review.
- Selecting an item shows its document in the view, with the same camera
  across the three states, and selects the item's object where it exists.
  An object missing from a state says so in the tag ("Fillet 2 doesn't
  exist in Main before merge"). A document the review shows for the first
  time moves clear of the dialog, and one it showed before comes back with
  the camera it had, also after `Cancel`.
- An input's button names its branch and its value, "Main" over "720 mm".
  Two stand side by side where they fit, more or longer ones one below the
  other. The chosen one is filled, and a second press takes the choice back.
- A press fills the button in the same frame, and the result and the list
  follow in the next. Several presses in a row are worked out one after the
  other, and `Merge` waits for them. On the web one took
  41 ms and 131 ms in the two projects above.
- Choosing an input on an item updates `Result` at once. Choosing the
  input the merge already gave counts as a choice too, and settles the
  item. The list then holds what the result has open and what was chosen:
  "Symmetric" chosen for an extent the merge left at All opens the item of
  its depth, and All chosen closes that item, as the result has no depth. A
  choice whose item another choice closes stays in the list when it was made
  first. Otherwise the review says "Your choice for Depth of Extrude 1 no
  longer applies." A choice that can't be written says why
  under its item and changes nothing. A `Merge` that waited for a choice given
  back or refused merges nothing.
- The value an item names is the one the result has. Where that is not the
  chosen one, it says both: "Both branches changed this. You chose 50 mm, but
  the result uses 20 mm.", as the limits of a joint hold its offset. Where the
  result no longer has the field: "The result no longer has this setting."
- Esc closes the review while nothing is chosen. With a choice it says
  "Press Cancel to discard your choices." Enter never merges.
- The footer: `Cancel` writes nothing, closes the review and shows the point
  of History from before it. `Merge`
  merges, and while items wait for a choice it reads `Merge (1 open)`
  and merges the same way, leaving them open. Items that need no choice
  (a repaired pick, a new step error, a skipped joint, a loop) are listed
  in the review only, don't count as left open, and show afterwards where
  the app shows them today (the step's error, the snap's warning mark).
- After a merge a notice says "Merged Tall into Main." or "Merged Tall
  into Main. Resolve 1 conflict in History.", followed by "Undo the merge
  on the Projects page." The tab leaves History and shows the open branch.
  Where the merge deletes the document of the tab, the tab closes and the
  notice shows on the tab beside it, or on the Projects page after the
  last one. A choice for a material is then undone in the nearest tab that
  stays, or else in the first document, and the notice names it. The
  review's choices are written right after the merge, each as a change of
  the data holding its field (section 8), or of the tab's for a material
  (section 7).

## 7. Items left to review

- Items also come without a merge: two people change the same field on
  one branch without either having seen the other's change, in a session
  or with offline edits that arrive later (`sessions.md`, a draft).
  Alex sets Leg's Length to 720 mm on Main while Robin, without Alex's
  change yet, sets 900 mm. Both changes stay, the one later in the log
  gives the value, and one item lists both inputs, as a merge's would
  (`history-semantics.md` section 6). Main reviews it with no second
  branch.
- `Resolve 1 conflict` stands last in the timeline's bottom row while the open
  branch has items left, whichever branch the timeline shows. It opens the
  dialog of section 6 titled "Review Main", with the items of every
  document of the project and one state, the branch as it is, so without
  the switch above the list. While items remain the dialog says "Each choice
  updates Main immediately." A choice is written at once and shows in the
  view, and the item leaves the list. The line above the footer says where
  to take it back, for example "Applied your choice for Offset of Datum 1.
  Undo it in Bracket.", or for
  an inline part "Undo it in Leg (in Table)." It goes once the choice is
  undone. With the last one settled the list says "No items left to review."
- The footer has only `Close`, across its whole width, as nothing waits to
  be written. `Close` and Esc show the point of History from before the
  review, or the present with the choices made when it was that.
- An input names the branch it came from, also after merges of further
  branches that changed the same field ("3 branches changed this: 50 mm on
  Main, 70 mm on Tall, 90 mm on Wide."), and after a merge of a branch that
  had the item open itself. One no merge brought names who made it once the
  app knows users by name (plan decision 19).
- Pressing the item of a saved view shows its document.
- Open items stay with the branch they were merged into, or made on, also
  after leaving History, closing the project and a restart. `Resolve 1 conflict`
  leads back to them.
- An item tells the current value too: "Both branches changed this: 720 mm
  on Main, 900 mm on Tall. Main has 760 mm now." Where that is none of the
  inputs, a further button `Keep 760 mm` keeps it, for a value no words fit,
  such as a saved view, `Keep the current value on Main`.
- Reviewing the merge itself later, with its three states, is `Show merge`
  (section 2).
- Choosing an input, or explicitly keeping the current value, is a
  change of the open branch: one undo step that settles the item. It
  belongs to the data holding the field, so Undo in that data's tab
  takes it back, wherever the review was open (section 8). Undoing it
  brings the item back, and Redo settles it again. A material belongs to
  no document, so Undo in the tab the review is open in takes that choice
  back, and the notice names its document. Every branch shares the
  materials, so someone who can only edit their own branch can't choose
  there: the item says why and stays open for somebody else.
- An item no merge brought reads "Two changes made apart set this: 720 mm,
  900 mm. Main has 900 mm now."
- An ordinary edit of that field changes the model and never settles the
  item: the item stays, listing both original inputs and the current
  value.
- An item whose competing change was undone since (on its branch, then
  merged again) goes away, since nothing competes any more, and comes
  back on Redo.
- Editing goes on while items are open. Affected steps show their
  ordinary build errors meanwhile.

## 8. Undo across switches and merges

Undo stays per tab and per session (plan decision 23), and these rules
say what a session is here and where a merge and its choices undo.

- Each branch the user opens has one editing session for as long as the
  project stays open in the app. Switching away parks it, switching back
  resumes it. Undo and Redo of every tab then reach the changes made on
  that branch before the switch, in their order, and never a change made
  on another branch. Edit Leg's Length to 720 mm on Main, switch to Tall
  and thicken the top, switch back: Undo in Leg's tab takes back 720 mm,
  and Redo brings it back. On Tall, Undo reaches only the top.
- Changes on another branch never clear the Redo of this one: an Undo on
  Main, a switch to Tall, edits there and a switch back leave Main's Redo
  as it was.
- A resumed session is one session of the log: its entries keep rising
  clocks and record what their writer had seen, the entries written on
  the other branch in between included, and its Undo walks only its own
  entries (`history-semantics.md` sections 2 and 4).
- Closing the project or quitting ends every session. The next time the
  project opens, each branch starts a new session with nothing to undo,
  as today, and only the kept drafts come back (section 3).
- A merge is one step of the project's Undo, in the session that pressed
  `Merge`, on the branch it merged into (`history-semantics.md` section
  7). Undo reaches it where it reaches every project change, on the
  Projects page while it shows the project. A tab's Undo never takes back
  a merge.
- Undo of a merge takes back everything it brought, and the items it
  made go with it. What was written after the merge stays: comments, saved
  views and materials, also a material a body got since or a choice gave it,
  and a copy of a document with the materials of its bodies. What somebody did since to
  what the merge brought goes with it: an answer to its comment, an edit
  of its view or its material. Redo brings back what it took and the
  items no choice settled, except that where a later merge took the same
  source further, the later merge decides (`history-semantics.md` section 4
  and point 10 of its section 15).
- Each choice made in the review, or later on a left item, is a change of
  its own in the data holding its field, written after the merge. Undo in
  that data's tab takes it back, for an inline part its own tab or `Edit in
  place`, and for a saved view the tab of its document. An Undo of the
  merge leaves it: the choice outlives the merge (`history-semantics.md` section 6). In Table,
  with Leg's Length at 720 mm on Main and 900 mm on Tall, merge Tall
  choosing 900 mm. Undo of the merge on the Projects page removes Tall's
  48 mm top and leaves Leg at 900 mm. Undo in Leg's tab then gives 720
  mm. Redo of the merge brings back the top and Leg's item, with 900 mm.
- A merge made before a switch stays in its branch's resumed session: on
  Main again after a visit to Tall, Undo on the Projects page still
  reaches the merge.
- Undo on the source after a merge changes the source alone until the
  next merge takes it (section 5).
- `Create and switch` writes no step of any Undo.

## 9. Screen sizes and touch

- The timeline gives each branch a row of its own. More rows
  than fit in the timeline's height scroll in it by the wheel or by a
  finger on the names, the open branch's row first. The names of changes
  stay above the rows and dates below them as the rows scroll. A branch
  picked in the menu scrolls into view, even when it was already selected.
  Turning a phone keeps the selected row in view.
- On Phone held sideways the buttons of the bottom row stand in the top
  row before `‹` and `›`, where there is width but no height to spare, and
  "Preview only" follows the date.
- On Phone held upright the menu and switch buttons share the space
  left beside `Create branch from here`. The menu shortens the name first,
  then the switch button if needed. The confirmation shows the full name.
  The merge review button also shortens a long destination name.
- On Phone the row of buttons scrolls sideways, `Return to latest` staying in the top row, `‹`
  and `›` where `history.md` section 8 puts them and `Tools` floating above
  the timeline, and row names end in an ellipsis.
- The confirmation for `Switch to Tall` is an opaque box in the middle (section
  3). The dialogs of `Create branch from here` and `Rename` and the merge review are dialogs, so
  the shell places them by size: floating on Wide and Medium, a bottom
  sheet held upright and a side sheet held sideways on Compact and Phone
  (`ux-core.md` section 5), with the timeline collapsed to its top row
  above a bottom sheet (`history.md` section 8), or hidden beside the
  review. On Phone held upright the review opens as tall as its first item
  with its buttons, under its title and the `Main`, `Tall` and `Result`
  buttons, so the model stays in view above it. With more items below, a
  line over the footer reads "3 items, 1 choice open."
  and `All items ⌃` opens them all, `Fewer ⌄` goes back. On Compact and on
  Phone held sideways it opens with its items. On the web the on-screen keyboard
  follows `web.md`.
- Touch: a tap selects a point or a row's mark, a long press shows a
  mark's tip, pinch and two fingers zoom and scroll the rows as one
  timeline does (`history.md` section 8), and the buttons take the touch
  target sizes of `ux-core.md` section 5.

## 10. Debug driver

- `msg branch:<new|switch|merge|rename|delete>` act on the project without
  History, and `dump` logs the branches with their authors, the open one
  marked (`docs/debug-driver.md`).
- In History `msg branchmenu`
  opens the branch menu and `msg branchpick:<name>` picks a branch in it.
- `msg branchfromhere`, `msg branchrename:<name>`, `msg switchproject` and
  `msg branchdelete:<name>` open their dialogs, `msg branchname:<name>`
  types into the name field, and `msg branchaccept` and `msg branchcancel`
  press the buttons.
- `msg reviewmerge` opens the review of the previewed branch into the open
  one, `msg reviewstate:<dest|source|result>` switches the view, `msg
  reviewitem:<n>` presses an item, `msg reviewchoose:<n>=<value>` chooses an
  input by its text or number, `msg mergeaccept` and `msg mergecancel` press
  the footer. `msg reviewleft` opens the items left to review.
- `dump` lists the branches with the open one, and for an open review its
  shown state and its items with their inputs, the chosen one starred.

## 11. Acceptance

- Preview Tall with a Main draft open, switch to Tall and back, and quit
  and reopen on each: the draft, its undo and the open items stay on
  their branch, other projects' tabs never change, and the user's open
  branch is theirs.
- Set Leg's Length to 720 mm on Main, switch to Tall, thicken the top,
  switch back: Undo in Leg's tab takes back 720 mm, Redo brings it back,
  and Tall's top stays. An Undo on Main, a switch to Tall with an edit
  there and a switch back leave Main's Redo. After the project closes and
  opens again, Undo has nothing to take back on either branch.
- In Table, with Leg's Length at 720 mm on Main and 900 mm on Tall, merge
  Tall choosing 900 mm. Undo in Table's tab doesn't reach the merge. Undo
  on the Projects page removes the 48 mm top and leaves Leg at 900 mm,
  then Undo in Leg's tab gives 720 mm, and Redo on the Projects page
  brings back the top and Leg's item with 900 mm. The same holds with a
  switch to Tall and back before the first Undo.
- In a project with only `Main`, the bottom row offers `Create branch from
  here`, which creates Tall and switches to it. Branching at a document's
  newest mark and at `Present` follows the check in `history.md` section
  10.
- Alex and Robin set Leg's Length to 720 mm and 900 mm on Main, neither
  having seen the other's change: one item, `Resolve 1 conflict` in the bottom
  row of a project with one branch, a review titled "Review Main" with
  one state, and choosing 720 mm settles the item and shows 720 mm.
- Branch from an earlier point of Main whose Assembly uses a part changed
  in its own tab: the new branch shows that point exactly, then grows on
  its own. A change arriving later with an earlier position enters neither
  the new branch nor a finished merge.
- Main sets the leg length to 720 mm and adds a shelf, Tall sets 900 mm
  and a 48 mm top: the result has the shelf, the top and 900 mm, with one
  item. Merge once without a choice and once choosing 720 mm, then
  reload: one item open in the first, none in the second. An edit to 760
  mm leaves the first item open, choosing a value settles it, Undo of the
  choice brings it back. Undo of the merge removes Tall's top and keeps
  the chosen value.
- Both branches set the leg to 720 mm: no item. One sets `width / 2`, the
  other 720 mm, both giving 720 mm: one item.
- Cancel writes no entry. A source changed during the review isn't taken.
  A broken joint, a failed step, a repaired pick, a document in a deleted
  folder and a loop in an Assembly further down each show as an item.
- Desktop and Phone sized windows, mouse and touch, checked with debug
  driver screenshots.

## 12. Changes to other specs

- `history.md`: the bottom row of the timeline in every project with
  `Create branch from here`, `Resolve 1 conflict` while items wait and the legend at
  its right end, and with two branches the branch menu,
  `Switch to Tall` and `Review merge into Main…`, fork and merge marks, and the
  review's tag in place of History's.
- `projects.md`: the Projects page shows each project on the user's open
  branch, and `Export project…` carries every branch.
- `attachments-and-step-import.md`: the `.hinagata` export holds every
  branch.
- `design-panel.md`, document title and its menu, and `ux-core.md` section
  5: the open branch in the small line, the bottom row on each size, and
  the placement of the review and the confirm.
- `saved-format.md` section 7: kept drafts come back on their branch.
  Sections 6 and "Branches and history": the open branch is the user's
  own. Stored as user state on the branch list since format version 2
  (`saved-format.md` section 14).
- `document-kinds.md`, Collaboration and branches: merges keep their
  review items.
- `steps.md`, Undo: Undo resumed after switching back to a branch, a
  merge undone on the Projects page and a choice undone in the tab of its
  data.
- `projects.md`: Undo on the Projects page reaches a merge.
- `sessions.md`: competing edits of two people on one branch wait as
  items of that branch (section 7).
- `materials.md`: library items group under `Materials` in the review.
- `docs/debug-driver.md`: the messages of section 10.

## Left to the implementation

- The exact wording of tips and notices beyond those quoted here.
