# Duplicating a document

Status: draft for the owner's review. Nothing here is built yet.
Duplicate is built with or after the format step for frozen history
(section 6).

Scope: `Duplicate` on a Part or Assembly document, from the Projects page
and from the open document's title menu: where the copy appears, its
name, what it holds and what it leaves behind, how an Assembly's inline
parts and placed documents are copied, and why later changes of the
original never reach the copy. Copying into another project is left out.

Builds on: the project page and its document rows (`projects.md`),
document kinds and inline parts (`document-kinds.md`), parameter
overrides (`assembly.md` section 11), stable names for faces and edges
(`naming.md`), attachments (`attachments-and-step-import.md`), the per
user camera, sections and visibility (`saved-format.md` section 6),
drafts and the recovery file (`saved-format.md` section 7), the document
title and its menu (`design-panel.md`), and what a copy holds of
materials and named views (`materials.md` section 3, `named-views.md`
section 3).

Decided by the owner on 2026-12-18: 10.1A, 10.2C, 10.3A and 10.4A, and
2.3A, which puts the stored form of a copy into the format step for
frozen history.

A sentence ending in "(open point N)" states the proposal of that open
point, which is not decided yet.

## Today

- `projects.md` lists `Duplicate` in the document row menu and
  `design-panel.md` lists `Duplicate document` in the title menu, and
  neither is built: the row menu reads `Open`, `Rename`, `Move to`,
  `Delete`, the title menu `Rename`, an inline part's entries, the
  workspace's own entries, `Export` and `Show in project`.
- A copy of a document can only be made by hand today, step by step.

## 1. Where Duplicate is

- The document row menu on the project page gets `Duplicate` after
  `Rename`: `Open`, `Rename`, `Duplicate`, `Move to`, `Delete`. The menu
  opens as before, by a right press or a long press on the row.
- The title menu of an open Part or Assembly document gets `Duplicate`
  after `Rename`.
- No dialog opens: the copy is made at once.
- Not offered: on folders, project cards, the rows of inline parts, in an
  inline part's title menu, in search results and in the Recent dropdown.
  A document whose content is lost keeps only `Delete` (`projects.md`).
- Greyed with its reason where this person can't write to what is on
  screen: an old state in the history, or a branch they may not edit.

## 2. Where the copy appears

- The copy lands in the same project and folder as the original.
- From the project page (10.1A) the page stays, and the copy's row is
  selected and scrolled into view, sorted by name like every row, its
  folder open. A filter that would hide the copy is cleared. Enter then
  opens it and F2 renames it, like any selected row.
- From the title menu (10.1A) the copy opens in a new tab, which comes to
  the front. The original's tab stays open as it was.
- When the copy can't be made (storage full, the original vanished),
  nothing is created, the selection and the tabs stay as they were, and
  the page says "Duplicating failed." with the reason, like a failed
  move.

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
  numbers, the parameters with their expressions, the body names, the
  material of each body from the same project library (`materials.md`
  section 3), reference images with their calibration and imported STEP
  steps. An Assembly as in section 5.
- Its own render setup with copies of the original's named views
  (`named-views.md` section 3), once named views exist.
- Faces and edges keep their names inside the copy (`naming.md`), so
  every pick of a step, a sketch or a joint finds the same face in the
  copy as in the original.
- Not an open draft: a step dialog, a sketch or an Assembly draft open on
  the original or on one of its inline parts, also one kept in the
  recovery file without an open tab (`saved-format.md` section 7), stays
  with the original and is neither accepted nor cancelled. The copy
  holds what was accepted before it, and a notice says "Only accepted
  changes were copied." (open point 3). The rollback position of the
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
  hidden parts).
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
- Making the copy is a change of the project, not of either document,
  from either menu. On the project page Ctrl/Cmd+Z takes it back, like a
  move (`projects.md`), closing the copy's tab, and Ctrl/Cmd+Y brings back
  the same document (open point 6). What that Undo does once the copy was
  changed is open point 1.
- Two people duplicating the same document at the same time both keep
  their copy. When both copies took the same name, the one with the
  higher log key shows with the next free number, by the merge rule for
  two documents created with one name (planned, plan step 22).
- How the copy is stored, one entry naming the exact history of the
  original it was copied from, is part of the format step for frozen
  history (`saved-format.md`, once approved, 2.3A). Duplicate is built
  with or after it, never on today's changes alone.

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
project is closed and opened.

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

## 9. Debug driver

`msg duplicate` duplicates the active tab's document from its title menu.
`msg duplicaterow:<n>` duplicates the n-th document of the shown project
by name, counted as `msg opendoc:<n>` counts. `dump` on the project page
names the selected row and its folder, and in a document tab the
document, its folder and whether the tab was opened by Duplicate.

## Left to the implementation

How the copy's row scrolls into view, the order in which a copy and its
inline parts appear while the page updates, and the wording of a
failure's reason.

## Left out

Copying into another project, copying an inline part on its own, copying
a folder, duplicating placed documents along with an Assembly, and a
choice of the copy's name or folder before it is made.

## Changes to other specs

Changed with this spec:
- `projects.md`: the document row menu's `Duplicate` points here.
- `design-panel.md`: the title menu's `Duplicate document` becomes
  `Duplicate`, after `Rename`, pointing here.

Once built:
- `docs/debug-driver.md`: the messages of section 9.

## Open points

Ordered by how much an implementer is blocked without the answer. "Blocks
the first build" marks those the first build of Duplicate needs.

1. Undo of a copy that was changed since. Blocks the first build.
   Proposal: Ctrl/Cmd+Z on the project page takes back the copy only
   while it has no change of its own and no open draft, after that
   `Delete` removes it. Alternative: Undo removes the copy with its
   changes and drops its open draft.
2. Several selected rows. Blocks the first build. Proposal: `Duplicate`
   copies each selected document and selects every copy. Alternative:
   greyed while more than one row is selected.
3. The notice about an open draft. Proposal: "Only accepted changes were
   copied." whenever a draft was left out. Alternative: no notice.
4. The copy's thumbnail before it renders. Proposal: the original's
   thumbnail at once. Alternative: the placeholder cube until it renders.
5. Duplicating an inline part. Proposal: not offered, `Move to own
   document` and then Duplicate does it. Alternative: a copy inside the
   same assembly, "Leg (2)", placed nowhere.
6. Undoing a copy made from the title menu. Proposal: only on the project
   page, as in section 6, since the copy starts with a fresh history.
   Alternative: Undo in the original's tab takes the copy back while
   nothing else changed there since.
7. A shortcut. Proposal: none, so no key copies a document by accident.
   Alternative: Ctrl/Cmd+D on a selected row and in a document tab.
8. The name of a copy. Proposal: a number in brackets, as names already
   count in the project. Alternative: "Bracket copy", as `materials.md`
   names a duplicated material ("PLA copy"), for both.
