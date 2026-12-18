# Branches and the merge review

Status: draft for the owner's review (step 25 of the foundations plan).
Nothing here is built yet.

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
  change all tabs of this project." (4.1A)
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
Everything else is a proposal: where the text below depends on one, it
names the open point.

## Today

- The project log already knows branches: every session declares its
  branch, a merge entry imports another branch, and a project can switch
  branch (`crates/project/src/branch.rs`, `Project::switch_branch` and
  `Project::merge_branch` in `crates/project/src/lib.rs`). Nothing in the
  app calls them, so every project has one line of work. Switching today
  starts a new session, so Undo of the old branch is gone
  (`crates/project/src/lib.rs:744`).
- A merge doesn't freeze what it took, and nothing records where both
  sides changed the same thing (plan, "The project log").
- A kept draft in the recovery file names its document and data, not a
  branch (`crates/cadara/src/ui/recovery.rs:18`).

## 1. What a branch is

- A branch is a named line of work of the whole project: every document,
  folder and inline part, never one document alone. It lives in the
  project and travels with it, in `Export project…` too.
- Every project starts with one branch, `Main` (open point 13).
- A branch has its name, who made it, and the branch and point it started
  from. Every branch shows in the list on every branch, also one started
  from another branch.
- One window shows one branch of a project: all its tabs show the same
  branch. Which branch is open is the user's own, like the camera: another
  user opening the project stays on theirs.
- The Projects page shows each project as on the user's open branch: its
  documents, folders, thumbnails and edit times. A kept draft on another
  branch is open point 16.
- Where the open branch shows outside History is open point 14.
- Undo stays per tab and per session (`steps.md`, Undo), so it reaches
  only changes made on the open branch. Each branch keeps its own open
  drafts with their undo, and switching back to a branch in the same run
  of the app keeps Undo and Redo of the changes made on it (plan step
  24).
- Renaming and deleting a branch are open point 12.

## 2. Branches in History

```
 ┌───────────────────────────────────────────────────────────────────────────┐
 │ Tall · Top · Thickness 24 to 48 mm                       [‹] [›]  Back to │
 │ Read only · Alex · 18 Dec, 10:14 · Change 9 of 12                 present │
 │ Preview only. The project is still on Main.                               │
 │ Main   ──●──○──◆──────●──────────────○──────────■──                       │
 │ Tall               ╰────────┃─────────○───────╯                           │
 │ [Main ▾] [One line] [Branch from here] [Switch project] [Review merge…]   │
 └───────────────────────────────────────────────────────────────────────────┘
```

- Once a project has more than one branch, the timeline of `history.md`
  gets a bottom row: the branch menu, `All branches`, `Branch from here`,
  `Switch project` and `Review merge…`, with the legend moved to
  its right end (hidden on Phone).
- The branch menu (`Main ▾`) lists every branch with its name, who made
  it and "open" on the open one. Picking one selects its newest point and,
  in one line, shows that branch's line.
- History opens on the open branch as one line. `All branches` expands it
  into one row per branch, named at its left, aligned in time, and then
  reads `One line` (open point 1).
- A branch's row starts where it started, joined to the point of its
  parent's row it came from, and a merge joins the last point it took of
  its source to the merge's mark on its destination. A fork shows in
  the timeline of every document that existed at it, since a branch
  starts from the whole project. Forks and merges have marks of their
  own, black, grey and blue as `history.md` sets them for the other marks.
- Selecting any point of any row works as in `history.md`: the tab shows
  the whole project at that point, read only.
- A merge shows in a document's timeline when it brought a change to the
  document or to a part or assembly it uses, and reads "Merged Tall into
  Main" with what it brought ("Leg · Length 680 to 900 mm"). Merges that
  touched nothing of it don't show, like other changes outside it.
- A document that doesn't exist at the selected point of a branch (made
  later, or deleted there) shows an empty view with "Table doesn't exist
  at this point of Tall." over it, and the timeline keeps working.
- How to look again at what a past merge brought is open point 15.

## 3. Previewing and switching

- A point of another branch is a preview: the other tabs stay on the open
  branch, and under the top row a line reads "Preview only. The project is
  still on Main."
- While the preview shows another branch, the bottom row offers `Switch
  project`. It asks in a confirm, an opaque box in the middle at every
  size like the Delete confirmation (`ux-core.md` section 5.2): "Switch
  Workshop to Tall?", "Every tab of this project shows the latest state of
  Tall. Your drafts stay on Main.", `Cancel` and `Switch project`.
- Switching moves every tab of this project to the branch's newest state,
  even when an earlier point was selected (open point 4). Tabs of other
  projects stay as they are. The tab leaves History and can edit.
- A tab whose document or inline part exists on the branch stays open on
  it. A tab whose data doesn't exist there is open point 3.
- Open drafts never end on a switch: switching away leaves each draft on
  its branch, and switching back shows it again with its dialog, values,
  picks and undo. A quit keeps them too, and each comes back on its
  branch after a restart (`saved-format.md` section 7). Only Accept
  (Finish for a sketch) or Cancel end a draft (`steps.md`).
- Shown and hidden steps, parts and sections are the ones last saved on
  the branch, since per user state belongs to the branch it was saved on
  (`saved-format.md` section 6). The camera after a switch is open point
  10.
- `Back to present` in a preview of another branch returns to the present
  of the open branch, and Esc too if `history.md` open point 14 holds.
- Looking at a branch never needs the right to edit it. Once sessions
  with roles arrive (plan decision 24), a branch the user can't edit
  opens read only after a switch too, with the tools of History.

## 4. Branch from here

- `Branch from here` in the bottom row starts a branch at the selected
  point, of the open branch or a previewed one, `Present` included.
- Its dialog names what it starts from: "Starts the whole Workshop project
  from Main at 16 Dec, 10:38. Your drafts stay on Main." A `Branch name`
  field holds a free name, selected for typing, above `Cancel` and
  `Create and switch`.
- An empty name, or one another branch has (ignoring case), is refused
  under the field with "Enter a name no other branch of this project
  has.", and the dialog and the selected point stay.
- `Create and switch` makes the branch from the whole project exactly as
  the preview showed it: a change arriving later with an earlier time
  (from another device, once projects sync) never enters it. Then the
  project switches to it as in section 3, and the tab shows its present,
  ready to edit. The next change goes onto the new branch.
- Open drafts stay on the branch they were made on.
- Undoing the creation of a branch is open point 9.
- Once sessions with roles arrive (plan decision 24), `Branch from here`
  needs the right to make a branch and is greyed with the reason
  otherwise.

## 5. Merging

- `Review merge…` in the bottom row, while the preview shows
  another branch, opens the merge review of that branch into the open
  branch (open point 2). It compares the newest state of both, whatever
  point of the source is selected. While the source has nothing the open
  branch lacks it is greyed with "Tall has no changes Main doesn't have."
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
  they arrive later with an earlier time. Where such a late change shows
  is open point 17.
- If the open branch changes while the review is open (an edit in another
  tab), the review updates its result and its items before it can be
  accepted (open point 8).
- A merge changes only the branch it merges into. The source stays as it
  was and can go on and be merged again: the next merge brings what
  changed since, including Undo. A change the source undid since the last
  merge is removed from the destination by the next merge, even when
  another branch merged into it earlier still carries that change (1.3A).
- A merge is one undo step: Undo takes back the whole merge with the
  choices made in its review, and Redo brings back exactly what it took
  (plan step 16a, 1.3A). Which tab's Undo reaches it is open point 5.

## 6. The merge review

```
 ┌ Merge Tall into Main ──────────────────────── [Main|Tall|Result] ┐
 │ Workshop · Table and 2 parts                                     │
 │ Leg                                                              │
 │   Length       Both branches changed this.     [720 mm][900 mm]  │
 │                The result uses 900 mm.                           │
 │ Table                                                            │
 │   Joint Leg 3  Snap 1 was found by its position, check it.       │
 │ The result keeps Main's shelf and Tall's 48 mm top.              │
 │                                 [ Cancel ][ Merge, 1 left open ] │
 └──────────────────────────────────────────────────────────────────┘
```

- The review is a dialog of the tab, placed like every dialog
  (`ux-core.md` section 5). Its title names the direction, "Merge Tall
  into Main", for as long as it is open.
- `Main`, `Tall` and `Result` (the branches' names and `Result`) switch the
  one view between the open branch before the merge, the source and the
  proposed result. The camera and the selection stay as they are, so a
  difference shows in place. It opens on `Result` (open point 11). A tag
  at the top left of the view, in the place of History's tag
  (`history.md` section 5), names what shows: "Main before merge",
  "Tall", "Result preview".
- Each of the three builds like any model. While one hasn't landed, its
  tag adds "building" and the build notice shows, and a state that fails
  shows its step errors, never the model of another state under its name.
- Items, grouped by document, with the documents that use a changed one
  further down included (an Assembly placing a changed part), and a group
  `Materials` for the project's material library once it exists
  (`materials.md` lists which library changes show):
  - A field both branches set to different inputs, neither having seen
    the other's: "Both branches changed this. The result uses 900 mm.",
    with one button per input, each with its unit. Two expressions that
    give the same value still differ. Two identical inputs are no item:
    both changes stay in History, and undoing one keeps the other's
    value.
  - A change of something the other branch deleted: "Fillet 2 was
    deleted on Main, so this change has no effect."
  - A constraint, joint or other reference whose target the other branch
    removed (a lost anchor), skipped in the result.
  - A change the other branch built on and then undid: its edits of the
    undone objects have no effect, and steps it added on them show step
    errors.
  - A pick repaired in the result (`naming.md`), worded as the Joints
    panel words a repaired snap (`document-kinds.md` section 5): "Snap 1
    was found by its position, check it."
  - A step error the result has and neither branch had.
  - A parameter both branches renamed, and the name that holds.
  - Two documents with one name in one folder: the one later in the log
    shows as "Bracket (2)".
  - A document whose folder the other branch deleted, now in the folder's
    parent.
  - A loop of assemblies placing each other (`document-kinds.md`, The
    loop check).
  - A sketch solved again because both branches changed it, when the
    solve fails.
- Selecting an item shows its document in the view, with the same camera
  across the three states, and selects the item's object where it exists.
  An object missing from a state says so in the tag ("Fillet 2 doesn't
  exist in Main before merge").
- Choosing an input on an item updates `Result` at once. Choosing the
  input the merge already gave counts as a choice too, and settles the
  item.
- The footer: `Cancel` writes nothing and closes the review. `Merge`
  merges, and while items wait for a choice it reads `Merge, 1 left open`
  and merges the same way, leaving them open. What happens to items that
  need no choice is open point 6.
- After a merge a notice says "Merged Tall into Main." or "Merged Tall
  into Main. 1 item left to review.", and the review's choices are written
  as changes of the open branch with the merge.

## 7. Items left to review

- Open items stay with the branch they were merged into, also after
  leaving History, closing the project and a restart. Where the user
  finds them again is open point 7.
- Reviewing them later shows the same three states and items, with the
  current value too: "Both branches changed this: 720 mm on Main, 900 mm
  on Tall. Main has 760 mm now."
- Choosing an input, or explicitly keeping the current value, is a
  change of the open branch: one undo step that settles the item. Its
  undo scope is the tab it was chosen in, like `Move to own document`
  (`document-kinds.md` section 3). Undoing it brings the item back, and
  Redo settles it again.
- An ordinary edit of that field changes the model and never settles the
  item: the item stays, listing both original inputs and the current
  value.
- An item whose competing change was undone since (on its branch, then
  merged again) goes away, since nothing competes any more, and comes
  back on Redo.
- Editing goes on while items are open. Affected steps show their
  ordinary build errors meanwhile.

## 8. Screen sizes and touch

- The expanded timeline gives each branch a row of its own. More rows
  than fit in the timeline's height scroll in it, the open branch's row
  first.
- On Phone the bottom row of buttons scrolls sideways like the tool strip
  (`ux-core.md` section 5.5), `Back to present` and `Tools` staying in the
  top row, and row names end in an ellipsis.
- The confirm of `Switch project` is an opaque box in the middle (section
  3). The `Branch from here` dialog and the merge review are dialogs, so
  the shell places them by size: floating on Wide and Medium, a bottom
  sheet held upright and a side sheet held sideways on Compact and Phone
  (`ux-core.md` section 5), with the timeline collapsed to its top row
  above a bottom sheet (`history.md` section 8). The review's short sheet
  holds its title, the `Main`, `Tall` and `Result` buttons and its footer,
  and `All items ⌃` opens the items. On the web the on-screen keyboard
  follows `web.md`.
- Touch: a tap selects a point or a row's mark, a long press shows a
  mark's tip, pinch and two fingers zoom and scroll the rows as one
  timeline does (`history.md` section 8), and the buttons take the touch
  target sizes of `ux-core.md` section 5.

## 9. Debug driver

New debug messages, proposed:
- `msg allbranches` toggles `All branches`, `msg branchpick:<name>` picks
  a branch in the branch menu.
- `msg switchproject` presses `Switch project` and confirms.
- `msg branchfromhere:<name>` creates a branch at the selected point and
  switches to it.
- `msg reviewmerge` opens the review of the previewed branch into the open
  one, `msg reviewstate:<dest|source|result>` switches the view,
  `msg reviewchoose:<item>=<value>` chooses an input, `msg mergeaccept`
  and `msg mergecancel` press the footer.
- `dump` lists the branches with the open one, the shown state of an open
  review, and the open items with their inputs.

## 10. Acceptance

- Preview Tall with a Main draft open, switch to Tall and back, and quit
  and reopen on each: the draft, its undo, Undo of the changes made on
  each branch in that run and the open items stay on their branch, other
  projects' tabs never change, and the user's open branch is theirs.
- Branch from an earlier point of Main whose Assembly uses a part changed
  in its own tab: the new branch shows that point exactly, then grows on
  its own. A change arriving later with an earlier position enters neither
  the new branch nor a finished merge.
- Main sets the leg length to 720 mm and adds a shelf, Tall sets 900 mm
  and a 48 mm top: the result has the shelf, the top and 900 mm, with one
  item. Merge once without a choice and once choosing 720 mm, then
  reload: one item open in the first, none in the second. An edit to 760
  mm leaves the first item open, choosing a value settles it, Undo of the
  choice brings it back. Undo of the merge takes it back whole.
- Both branches set the leg to 720 mm: no item. One sets `width / 2`, the
  other 720 mm, both giving 720 mm: one item.
- Cancel writes no entry. A source changed during the review isn't taken.
  A broken joint, a failed step, a repaired pick, a document in a deleted
  folder and a loop in an Assembly further down each show as an item.
- Desktop and Phone sized windows, mouse and touch, checked with debug
  driver screenshots.

## 11. Changes to other specs

- `history.md`: the bottom row of the timeline with the branch menu,
  `All branches`, `Branch from here`, `Switch project` and `Review
  merge…`, the legend at its right end, fork and merge marks, and the
  review's tag in place of History's.
- `projects.md`: the Projects page shows each project on the user's open
  branch, and `Export project…` carries every branch.
- `attachments-and-step-import.md`: the `.cadara` export holds every
  branch.
- `design-panel.md`, document title and its menu, and `ux-core.md`
  section 5: the open branch where open point 14 puts it, the bottom row
  on each size, and the placement of the review and the confirm.
- `saved-format.md` section 7: kept drafts come back on their branch.
  Sections 6 and "Branches and history": the open branch is the user's
  own. How it is stored is decided with the format of stage B.
- `document-kinds.md`, Collaboration and branches: merges keep their
  review items.
- `steps.md`, Undo: Undo of a merge and of a choice in the review.
- `materials.md`: library items group under `Materials` in the review.
- `docs/debug-driver.md`: the messages of section 9.

## Open points

Ordered by how much the first implementation step (plan step 26) waits on
the answer. The first seven block it.

1. (blocks step 26) Branches in History. Proposal: `All branches`
   expands the timeline into one row per branch, as the accepted draft
   showed (pick). Alternative: only the branch menu, one branch's line at
   a time.
2. (blocks step 26) Merge direction. Proposal: only into the open branch,
   so merging into another branch means switching to it first (pick).
   Alternative: the review lets the user choose the destination.
3. (blocks step 26) Tabs whose data doesn't exist on the branch switched
   to. Proposal: they close, and come back when the user switches back,
   and the Projects tab shows the project when no tab remains (pick).
   Alternative: they stay open, greyed with "Bracket doesn't exist on
   Tall."
4. (blocks step 26) Switching from an earlier point. Proposal: `Switch
   project` opens the branch's newest state whatever point is selected
   (pick). Alternative: `Switch project` only at the branch's newest
   point, greyed elsewhere with "Select the newest point, or use Branch
   from here".
5. (blocks step 26) Where Undo of a merge lives. Proposal: Undo in the tab
   where `Merge` was pressed (pick). Alternative: `Undo merge` in the
   merge mark's menu in History only.
6. (blocks step 26) Items that need no choice (a repaired pick, a new
   step error, a skipped joint, a loop). Proposal: listed in the review
   only, then shown where the app shows them today (the step's error, the
   snap's warning mark), and not counted in `Merge, 1 left open` (pick).
   Alternative: they stay in the item list until the user dismisses each.
7. (blocks step 26) Where open items wait. Proposal: `Review 1 item` in
   the timeline's bottom row and a count in the title box's small line
   (pick). Alternative: an item list in the side panels, under Design or
   Parts.
8. The open branch changing during the review. Proposal: the review
   updates and shows "Main changed, review the result again." before
   accepting (pick). Alternative: accepting merges into the newest state
   without a second look.
9. Undoing `Create and switch`. Proposal: not undoable, a branch is
   removed by deleting it (open point 12) (pick). Alternative: Undo right
   after it removes the branch and switches back.
10. The camera after a switch. Proposal: each tab keeps the camera it had
    (pick). Alternative: each tab takes the camera last saved on that
    branch.
11. Which state the review opens on. Proposal: `Result` (pick).
    Alternative: the open branch, so the first switch shows what the merge
    adds.
12. Renaming and deleting branches. Proposal: the branch menu's row menu
    with `Rename` and `Delete`, `Main` deletable only while another branch
    is open (pick). Alternative: leave both out of the first version.
13. Name of the first branch. Proposal: `Main` (pick). Alternative: the
    project's name.
14. Where the open branch shows outside History. Proposal: the title box's
    small line ("Assembly · Tall") and the tab's tip, once the project has
    two branches (pick). Alternative: only in History.
15. Looking again at a past merge. Proposal: the merge mark's description
    offers `Show merge`, which opens its review read only with the three
    states as they were (pick). Alternative: the merge mark shows only the
    result, like any point.
16. A kept draft on a branch that isn't open, on the Projects page.
    Proposal: the pencil mark shows, its tip naming the branch (pick).
    Alternative: only drafts of the open branch mark.
17. A change of the source that arrives after a merge with an earlier
    time (the plan's "not yet merged"). Proposal: it shows on the source's
    row after the merge's line, with "Not merged into Main yet" in its
    description (pick). Alternative: it shows where its time puts it, and
    only the next merge's review lists it.

## Left to the implementation

Taken from the draft as proposals, with no answer needed from the owner
unless he wants one:
- The shapes of fork and merge marks (the draft drew diamonds and
  squares), row heights and where row names cut.
- The name offered for a new branch (the draft offered "Variant 1").
- The exact wording of tips and notices beyond those quoted here.
