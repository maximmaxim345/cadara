# Duplicating a document

Status: built on format version 2 (section 6), except what needs parts
of the app not built yet: several selected rows and the session notices
of section 6.2. Each is named where it applies.

Scope: `Duplicate` on a document of any kind, from the Projects page
and from the open document's title menu: where the copy appears, its
name, what it holds and what it leaves behind, how an Assembly's inline
parts and placed documents are copied, and why later changes of the
original never reach the copy. Copying into another project is in
`copy-to-project.md`.

Builds on: the project page and its document rows (`projects.md`),
document kinds and inline parts (`document-kinds.md`), parameter
overrides (`assembly.md` section 11), stable names for faces and edges
(`naming.md`), attachments (`attachments-and-step-import.md`), the per
user camera, sections and visibility (`saved-format.md` section 6),
drafts and the recovery file (`saved-format.md` section 7), the document
title and its menu (`design-panel.md`), and what a copy holds of
materials and named views (`materials.md` section 3, `named-views.md`
section 3), the history rules of a copy, fixed ids and user state
(`history-semantics.md` sections 8 to 10), live sessions and their
offline work (`sessions.md`) and the banner of a failed autosave
(`export.md`).

Decided by the owner on 2026-12-18: 10.1A, 10.2C, 10.3A and 10.4A, and
2.3A, which puts the stored form of a copy into the format step for
frozen history. Decided by the owner in the review of this spec:
Duplicate stays in the project's Undo, which takes a copy back only
while nothing the copy owns was changed or has a draft open (section 6).
Decided on 2026-12-20 as their proposals said: several rows, the notice
about a draft, the thumbnail, inline parts, Undo of a copy made from the
title menu, no shortcut and the name.

## Today

- The row menu reads `Open`, `Rename`, `Duplicate`, `Move to`, `Delete`,
  and the title menu starts with `Rename` and `Duplicate`
  (`design-panel.md`).
- Rows are selected one at a time, so Duplicate always copies one
  document.

## 1. Where Duplicate is

- The document row menu on the project page gets `Duplicate` after
  `Rename`: `Open`, `Rename`, `Duplicate`, `Move to`, `Delete`. The menu
  opens as before, by a right press or a long press on the row.
- The title menu of an open document gets `Duplicate` after `Rename`.
- No dialog opens: the copy is made at once.
- No shortcut copies a document.
- With several rows selected, once rows can be selected together,
  `Duplicate` copies each selected document and selects every copy.
- Not offered: on folders, project cards, the rows of inline parts, in an
  inline part's title menu, in search results and in the Recent dropdown.
  `Move to own document` and then Duplicate copies an inline part. A
  document whose content is lost keeps only `Delete` (`projects.md`).
- Greyed with its reason where this person can't write to what is on
  screen, like an old state in the history ("Read only in History").

## 2. Where the copy appears

- The copy lands in the same project and folder as the original.
- From the project page (10.1A) the page stays, and the copy's row is
  selected and scrolled into view, sorted like every row, its
  folder open. A filter that would hide the copy is cleared. Enter then
  opens it and F2 renames it, like any selected row.
- From the title menu (10.1A) the copy opens in a new tab, which comes to
  the front. The original's tab stays open as it was.
- The copy's row and tab show the original's thumbnail at once, until the
  copy's own renders.
- When the copy can't be made (the original vanished or lost its
  content meanwhile, a data of it can't be copied, the name can't be
  used as a path), nothing is created, the selection and the tabs stay
  as they were, and the page says "Duplicating failed." with the reason,
  like a failed move: "The document no longer exists.", "The document
  lost its content." or that the copy's name is not a valid document
  path.
- Full storage is no such failure: the copy is made in the open project
  at once and saved by autosave like any change. When that save fails,
  the copy stays, its tab stays open and takes edits, and every page
  shows the banner of a failed autosave, "Autosave failed, retrying."
  with the reason. Autosave tries again on its next round and saves the
  copy with every change made since, and the banner goes once a write
  succeeds (`export.md`), as today. Closing the window while the write
  fails keeps it open once with the error showing, as for any change.

## 3. The copy's name

- The copy is named after the original with the first free number in
  brackets, starting at (2): `Bracket` gives `Bracket (2)`, then
  `Bracket (3)` once that is taken.
- A name that already ends in a number in brackets counts on from it:
  duplicating `Bracket (2)` gives `Bracket (3)`, or the next free one.
  This is the rule names already follow in the project
  (`Path::increment_name_suffix`), as "Move to own document" names `Leg
  (2)` (`document-kinds.md` section 3).
- A name counts as taken when a document or a folder in that folder holds
  it, as for moving and new folders (`projects.md`).
- Renaming works as on any document afterwards.

## 4. What the copy holds

The copy is a document of its own (10.2C): it starts with what the
original held when Duplicate was chosen, and from then on the two change
separately.

- What was accepted, as it was: a Part's Design tree with every step and
  sketch, suppressed steps and steps that fail included, their names and
  numbers, the parameters with their expressions, the body names, how a
  body is laid flat, the material of each body from the same project library
  (`materials.md` section 3), reference images with
  their calibration and imported STEP
  steps. An Assembly as in section 5.
- Its own render setup with copies of the original's named views
  (`named-views.md` section 3), under the id section 6.3 gives it.
- Its own comments, a copy of each thread pinned to the copy's own part and
  inline parts (`comments.md` section 3), under the id section 6.3 gives
  them. A thread about a part that moved to its own document is left out.
- Faces and edges keep their names inside the copy (`naming.md`), so
  every pick of a step, a sketch or a joint finds the same face in the
  copy as in the original.
- Not an open draft: a step dialog, a sketch or an Assembly draft open on
  the original or on one of its inline parts, also one kept in the
  recovery file without an open tab (`saved-format.md` section 7), stays
  with the original and is neither accepted nor cancelled. The copy
  holds what was accepted before it, and a notice says "Only accepted
  changes were copied." whenever a draft was left out. The rollback
  position of the
  Design tree, the selection and an open tool stay with the original
  too.
- A fresh history: the copy's tab starts with nothing to undo or redo.
  Changes to the copy undo in its own tab.
- Files the original uses (reference images, imported STEP files) are the
  same files, so a copy takes no extra room for them
  (`attachments-and-step-import.md`).
- The copy is placed nowhere: every assembly that placed the original
  still places the original.

### The view the copy opens with

- The person who duplicates gets their own view of the original in the
  copy (10.3A): the camera and its projection, the saved sections with
  their eyes, the steps and parts shown and hidden (in an Assembly, the
  hidden parts, also those inside placed Assemblies).
- From an open tab that is the view the tab shows when Duplicate is
  chosen, as switching tabs would save it, in sketch mode the view from
  before the sketch (`saved-format.md` section 6). Without a saved view
  the copy opens framed like any document.
- Nobody else's view is copied: other people open the copy as they open
  a new document.
- From then on the views of the two are separate.

## 5. Assemblies

- An Assembly's own inline parts are copied with it, each once, also the
  ones placed nowhere, and every placement of an inline part in the copy
  shows the copied part (10.4A).
- Placed Part and Assembly documents stay linked: the copy places the same
  documents as the original.
- Kept as they were: the placements with their names, numbers, order and
  positions, grounding, parameter overrides, the joints with their snaps,
  offsets and limits, the Assembly's parameters, and placements whose
  source is missing, which stay missing.

Example: `Table` holds an inline `Leg` placed four times, an inline
`Brace` placed nowhere and a placed `Bolt` document. Duplicating gives
`Table (2)` with its own `Leg` and `Brace`, listed under it on the project
page and opening as "Leg (in Table (2))".

- Changing the `Leg` of `Table (2)` changes its four placements, and
  `Table` keeps its legs.
- Changing the `Bolt` document changes both tables.
- An assembly that places `Table` still places `Table`.

## 6. Later changes never reach the copy

- Once made, the copy no longer follows the original: undoing the
  original's last change, deleting the original, or a change of the
  original made by someone else before the copy and arriving later, all
  leave the copy as it was made (10.2C).
- Two people duplicating the same document at the same time both keep
  their copy. When both copies took the same name, the one with the
  higher log key shows with the next free number, by the merge rule for
  two documents created with one name.
- The copy is stored as one change, `DuplicateDocument`, naming the
  exact history of the original it was copied from, in format version 2
  (`saved-format.md` section 14.8, 2.3A). Duplicate is built on it, never
  on today's changes alone.

### 6.1 Undo and Redo of the copy

- Making the copy is a change of the project, not of either document,
  from either menu (decided in the review). On the project page Ctrl/Cmd+Z
  takes it back, like a move (`projects.md`), closing the copy's tabs,
  and Ctrl/Cmd+Y brings back the same document under the same ids. Undo
  in a tab never takes the copy back, since the copy starts with a fresh
  history and the original's history doesn't hold it.
- Undo takes the copy back only while nothing the copy owns has changed:
  its primary data, each of its inline parts, its render setup and its
  comments. A change still in effect, by anyone, that this device holds
  counts, also one made in another document, such as deleting a material
  that a body of the copy has. An edit of the material itself does not, as
  the library is the project's. A change counts too that a merge brought to
  the open branch and its writer undid only on their own branch since, as
  the copy still shows it here. And so does a draft open on any of them
  that this device knows: in a tab, kept in the recovery file, or another
  person's draft it shows (`sessions.md` section 4). The view seeded with
  the copy (section 4) and later camera, section and eye changes are user
  state and don't count.
- Otherwise that Undo takes nothing back, the copy stays, and the page
  says "Table (2) was changed since it was made, so Undo can't take it
  back. Delete it instead.". Delete then removes it like any document,
  behind its confirm.

### 6.2 A change that arrives after the copy was taken back

The check of 6.1 sees only what this device holds. Robin received
`Table (2)` and edits its inline Leg offline, while Maxim, who sees no
change, takes the copy back with Undo.

- When Robin reconnects, their change is checked like any write
  (`sessions.md` section 3). Their role allows it, so it is accepted and
  kept in the project's history, but the data it changes is gone, so it
  has no effect (`history-semantics.md` sections 6 and 10). It is not
  refused work: nothing about it broke a rule.
- Finding it (once sessions show notices, `sessions.md`): once their
  change is accepted, Robin's device says "Maxim took back
  Table (2), so your change to Leg in Table (2) has no effect.", with
  `Keep in a separate project`, and the status's tip lists the change
  as having no effect (`sessions.md` section 5).
  Maxim's device says "Robin changed Leg in Table (2) after you took it
  back.", with `Redo` while Maxim's Redo can still bring the copy back.
- Recovering in the project: Redo of the copy by the one who took it
  back, while their Redo still holds it, brings back `Table (2)` under the
  same ids, and Robin's change applies to it, since it names those
  ids ([History semantics, section 9](history-semantics.md#9-duplicate)). Robin can't redo another
  person's Undo, since Undo stays per session.
- Recovering on their own: `Keep in a separate project` writes a new,
  independent project on Robin's device, "Workshop (offline copy)", as
  refused work is kept (`sessions.md` section 6): the project as their
  device held it when they made the change, `Table (2)` with their change
  included. It changes nothing in the shared project.
- Once Maxim's Redo is gone and nobody kept a separate project, the
  change stays in the history with no effect.

### 6.3 Which ids the copy gets

- A fresh document id, and a fresh data id for its primary data and for
  each of its inline parts, chosen once when the copy is made and stored
  with it in the change's `data` (`history-semantics.md` section 9). Receiving the copy twice
  makes one copy, and Redo brings back these same ids.
- Data whose id is fixed by its purpose and owner gets no fresh random
  id: the copy's render setup, and its comments alike, takes the id fixed
  for the copy as its owner, the same id every peer derives when the copy's first view is
  saved (`named-views.md`, `history-semantics.md` section 8). A view
  saved in the copy later, also offline by someone else, lands in that
  one render setup and never makes a second.
- The project's material library is project wide and not copied: the
  copy's bodies name the same materials (`materials.md`). Those only a
  merge brought are added to the library again before the copy is made, a
  deleted one as deleted, so the copy keeps them when that merge is undone
  (`branches.md` section 8). Someone who can only edit their own branch
  adds none.
- The view seeded for the person duplicating (10.3A) is their user
  state, written beside the copy and not part of it
  (`history-semantics.md` section 9).
- Ids inside the copied data stay as they are: steps, sketch entities,
  parameters, instances, joints and the names of faces and edges, since
  each counts only within its data. References from the copy's
  placements to its inline parts point to the new ids, references to
  placed documents stay (section 5).

## 7. Screen sizes, touch and the web

- On Compact and Phone the title menu sits in the title box at the top of
  the drawer (`ux-core.md` section 5.4). Duplicate there opens the copy in
  a new tab, which the document switcher then shows.
- On touch a long press on a row opens its menu (`projects.md`), and the
  menu's rows are touch targets.
- On the web the copy is stored in the browser's storage like any
  document, and its files are the original's files.

## 8. Acceptance

Each check passes when the stated result holds, and again after the
project is closed and opened where the check doesn't say what reopening
shows.

1. A filtered project page where `Bracket (2)` is taken by a document and
   `Bracket (3)` by a folder: Duplicate on `Bracket` selects a new
   `Bracket (4)` row in view, F2 renames it, Ctrl/Cmd+Z takes it back and
   Ctrl/Cmd+Y brings back the same document.
2. Duplicate from the title menu of a Part with a step dialog open and
   the camera moved since the tab opened: the copy opens in a new tab
   with that camera and without the draft, the notice shows, and the
   original's draft is still open in its tab.
3. A Part with a constrained sketch, an expression, a suppressed step, a
   named body with a material, a section, a hidden body, a reference
   image and a STEP import: the copy holds each, its picks find the same
   faces, and the project holds no second copy of either file.
4. The Table example with a revolute joint, a grounded placement and two
   placements with different overrides: the copy has its own Leg and
   Brace, the Bolt is shared, and editing the copy's Leg leaves `Table`
   unchanged.
5. A Part with an Extrude of 8 mm duplicated, then the original undone
   to 5 mm and deleted: the copy stays 8 mm.
6. An assembly that places the original: it still places the original
   after the copy is made.
7. `Table (2)` made, then a value of its inline Leg changed: Ctrl/Cmd+Z
   on the project page leaves the copy and shows "Table (2) was changed
   since it was made, so Undo can't take it back. Delete it instead.".
   The same with no change but a sketch draft open on that Leg, also
   after its tab closed with the draft kept, and with only the camera
   moved in the copy, which Undo does take back.
8. Two peers in a session: Robin receives `Table (2)` and changes its Leg
   offline, Maxim takes the copy back, Robin reconnects. On both peers
   the history holds Robin's change with no effect and no `Table (2)`.
   Robin's notice offers `Keep in a separate project`, which makes a
   project holding `Table (2)` with their change, and Maxim's Redo brings
   back `Table (2)` with the change on both peers under the same ids.
9. Writes made to fail after Duplicate from the title menu: the copy's
   tab stays open and takes an edit, every page shows "Autosave failed,
   retrying.", and once writes succeed the banner goes and the project
   opens again with the copy and the edit.
10. `Duplicate` chosen in a row's open menu after another peer's
    deletion of that document arrived: nothing is created, the tabs and
    the selection stay, and the page says "Duplicating failed." with the
    reason.
11. A Part with a saved view duplicated, then a view saved in the copy
    on two peers offline: after they sync the copy holds one render
    setup, under the id fixed for the copy, with both views, and the
    original's render setup is unchanged.

## 9. Debug driver

`msg duplicate` duplicates the active tab's document from its title menu.
`msg duplicaterow:<n>` duplicates the n-th document of the shown project
by name, counted as `msg opendoc:<n>` counts. `msg docmenu:<n>` opens
that row's menu at the pointer and `msg filter:<text>` types into the
page's filter. `dump` on the project page names the selected row, its
folder and the filter, and in a document tab the document, its folder
and whether the tab was opened by Duplicate (`docs/debug-driver.md`).

The checks of section 8 are `crates/cadara/tests/duplicate.rs` (1, 7 and
10), `crates/cadara/tests/duplicate_part.rs` (2, 3, 5 and 9) and
`crates/assembly-module/tests/duplicate.rs` (4, 6 and 8 between two
peers in the project). Not checked yet: the material of 3 and all of 11.
The notices and `Keep in a separate project` of 8 are not built.

## Chosen in the implementation

- The page scrolls the least that shows the copy's row with 24 px above
  and below it, and doesn't scroll when the row already shows.
- A copy and its inline parts are one change, so they appear together.
- The failure reasons are the sentences of section 2.

## Left out

Copying an inline part on its own, copying a folder, duplicating placed documents along with an Assembly, and a
choice of the copy's name or folder before it is made.

## Changes to other specs

Changed with this spec:
- `projects.md`: the document row menu's `Duplicate` points here.
- `design-panel.md`: the title menu's `Duplicate document` becomes
  `Duplicate`, after `Rename`, pointing here.

Changed when Duplicate was built:
- `docs/debug-driver.md`: the messages of section 9.
- `history.md`: the title menu's entry is `Duplicate`.
- `saved-format.md` section 12: the Assembly module has the remap hook.

Once sessions show notices:
- `sessions.md` sections 5 and 6: a change that has no effect after a
  copy was taken back, with `Keep in a separate project` (section 6.2).
