# Editing a part in place in its assembly

Status: draft for the owner's review (step 54 of the foundations plan).
Nothing here is built yet. Replaces the description of editing in place
in `document-kinds.md` section 4 ("Nested workspaces"), which keeps the
interfaces.

Scope: editing a placed part with the Part's tools inside the Assembly
tab, the rest of the assembly dimmed around it, how the part's values and
each placement's overrides show while editing, previews of every
placement, and going back to the assembly.

Builds on: Part and Assembly documents, inline parts and tabs
(`document-kinds.md`), placements and their parameter overrides
(`assembly.md` section 11), drafts, Esc, Undo and previews (`steps.md`),
kept drafts and the recovery file (`saved-format.md` section 7), the
Parameters panel (`design-panel.md`), the suggestion bar and screen sizes
(`ux-core.md` sections 3 and 5).

Decided by the owner on 2026-12-18: 7.1A ("Add Edit in place to the menu
and selection actions. Keep double-click opening the source tab."), 7.2A
("Show both values, edit the source and explain which placements follow
it.") and 7.3A ("Keep the draft and return to the committed assembly.").
Decided in the approved plan (decision 45): the user edits the source
part, previewed under each placement's overrides, and a part references
nothing outside itself.

A sentence ending in "(open point N)" states the proposal of that open
point, which is not decided yet.

## Today

- A placed part is edited in its own tab: `Open` in the instance row
  menu and on the suggestion bar for one selected part, or a double click
  on its row in the Parts panel, opens the Part document's tab or the
  inline part's tab ("Leg (in Table)").
- The tab already has a place for the assembly it is edited inside
  (`Tab::host`), and every viewport plugin takes an `Embedding` with a
  placement and a draw mode, `Normal` or `Dimmed`. Nothing sets them yet.
- An assembly draws the committed model of its parts, never an open
  draft of them.

## 1. Entering

- The instance row menu of the Parts panel gets `Edit in place` after
  `Open`, and so does the suggestion bar for one selected part (7.1A).
- `Open` and a double click on the row still open the part's own tab.
- It works for a placed Part document and for an inline part alike.
- `Edit in place` is greyed with its reason:
  - on a placed assembly: "Open Pedestal to edit its parts in place"
    (open point 1),
  - while the Assembly has a draft open, like `Move` and `Ground`,
  - on a placement whose source is missing, with the reason its Parts row
    shows,
  - where the project shows read only (an old state, or a guest with
    `View only` access in a live session): the reason that greys every
    writing tool there.
- Entering keeps the Assembly tab. Its camera, selection, open panels and
  where the Parts panel was scrolled are put aside for Back (section 5).
  The camera stays where it was (open point 7).

## 2. What the tab shows

- The shell's title box reads `‹ Back to Table` above the part's name,
  "Leg", with "Leg 2 in Table" in small type below: the source part,
  then the placement being edited.
- The header holds the Part's toolbar groups, and the history group is
  the Part's: Undo and Redo step the source part's history, its draft's
  while one is open (`steps.md`, Undo).
- The left column holds the source part's Design, Parts and Parameters
  panels, the same as in its own tab.
- The view draws the edited placement as the Part's tab draws the part,
  where the placement sits in the assembly, with this placement's
  overrides in effect. The rest of the assembly draws dimmed around it.
  Every other placement of the same part draws dimmed too, previewing the
  open draft under its own overrides (section 3).
- The edited placement is hidden from the assembly's own drawing while in
  place, so it never shows twice. This hide lives in the tab's session,
  never in the user's saved hidden parts, so parts hidden in the assembly
  stay hidden and entering or leaving never changes which parts the
  assembly hides.
- Picks land in the part's own coordinates: a sketch on a face of Leg 2,
  a hole's position and a datum's offset read as they do in Leg's own
  tab, wherever and however turned Leg 2 sits.
- Steps pick only on the edited part. The dimmed parts are there to see,
  and no step can pick, project or reference them, since a part
  references nothing outside itself (Measure: open point 9).
- The camera works as everywhere: orbit, pan, zoom, the view cube and
  `View ▾`.

## 3. Values and overrides

- Editing in place changes the source part (7.2A). A value typed into a
  step, a sketch or the Parameters panel is the part's own and holds in
  its own tab and at every placement that doesn't override it.
- In the Parameters panel each row shows the source's expression and
  value with its unit, the field that edits it. Under it the row names
  the placements in this assembly that override the parameter, with
  their value, an expression shown as `assembly.md` section 11 shows it
  ("Leg 2 uses `width * 2` = 160 mm"), and which placements follow the
  source ("Leg 1, Leg 3 and Leg 4 follow this value", or "All 4
  placements follow this value" when none overrides it). The edited
  placement is named first when it overrides the parameter. This shows
  for every parameter, also when the edited placement itself follows the
  source.
- Changing the source keeps every override. With Leg placed four times
  and Leg 2 overriding `length` with 820 mm, changing `length` from 680
  to 740 mm previews 740 mm on Leg 1, 3 and 4 and keeps 820 mm on Leg 2,
  whichever of the four is edited in place. Changing `width` to 80 mm
  changes all four.
- To change one placement only, the Assembly's `Parameters` row action
  stays the way (`assembly.md` section 11), after Back.
- While a draft is open, every placement of the part previews it under
  its own values, so joints solve and fail on the previewed geometry
  and an error badge shows on a placement the draft breaks. Exports and
  thumbnails keep the committed model.

## 4. Drafts, Accept and Undo

- A part has one draft, wherever it is edited: in place and in its own
  tab it is the same draft, with the same dialog, values and draft
  history. Opening the part's tab while editing in place shows that
  draft there too.
- Accept (Finish for a sketch) writes one ordinary change of the source
  part, undone like any other in its history, from in place or its own
  tab. Cancel puts back the committed source.
- Nothing about a placement or an override is ever written into the
  source part.
- A change of the source made elsewhere while in place (its own tab,
  another person) rebuilds the view, and an open draft is rebased onto
  it as the recovery file does (`saved-format.md` section 7).

## 5. Back

- `‹ Back to Table` in the title box ends editing in place (7.3A). An
  open draft stays open under the source part: Back neither accepts nor
  cancels it.
- The Assembly comes back as it was left: its camera, selection, panels
  and toolbar, every placement drawn from the committed part, no preview.
- The kept draft shows the pencil mark on the source part's row and tab,
  as any kept draft does, and on the placement's row in the Parts panel
  (open point 11). `Edit in place` on any of its placements, or opening
  the part's tab, shows the draft and its dialog again.
- Esc keeps its ladder in place (`steps.md`, Esc) and never leaves
  editing in place on its own (open point 6).
- When the edited placement goes away while in place (deleted in another
  tab, undone, a merge), the tab goes back to the assembly with "Leg 2 was
  removed, so editing in place ended.", and an open draft stays with the
  source part.
- Switching to another tab and back returns to editing in place.
  Closing the tab or the app keeps the open draft like any other
  (`projects.md`, Document tabs), and the Assembly opens again outside
  editing in place.

## 6. Screen sizes, touch and the web

- On Compact and Phone the title box with `‹ Back to Table` sits at the
  top of the drawer (`ux-core.md` section 5.4), and a `‹ Table` button
  floats in the bottom row beside the panel button and the document
  switcher (`ux-core.md` section 5.5), clear of the sketch chip and a
  collapsed side sheet at the top left (open point 8).
- A long press on a part's row opens its menu with `Edit in place`, and
  the suggestion bar's tile has the size of a touch target on touch
  (`ux-core.md` section 6.2).
- Step dialogs in place become sheets as anywhere (`ux-core.md`
  section 5.2), and the camera frames the free area around them.
- On the web the previews of the other placements build in the Web Worker
  like any build (`background-rebuild.md`), each placement keeping its
  last model until its preview lands.

## 7. Acceptance

Each check uses a Table with Leg placed four times, Leg 1 grounded, Leg 2
turned 90 degrees, joined to the top by a revolute joint and overriding
`length` with 820 mm, and passes when the stated result holds.

1. `Edit in place` on Leg 2: the view shows Leg 2 at its placement and
   the rest dimmed, the title box reads `‹ Back to Table`, Leg, "Leg 2 in
   Table", and the Parameters row of `length` names Leg 2 with 820 mm
   and Leg 1, Leg 3 and Leg 4 as following.
2. The same on Leg 1: the row names Leg 2 with 820 mm as overriding.
3. A sketch on an end face of Leg 2: its points read in Leg's
   coordinates, equal to the same sketch made in Leg's own tab.
4. `length` changed to 740 mm in a draft: Leg 1, 3 and 4 preview 740 mm,
   Leg 2 stays 820 mm, the joint solves on the previewed geometry, and an
   export during the draft holds the committed 680 mm legs.
5. Back with the draft open: the Assembly's camera and selection come
   back, every leg draws committed, the pencil mark shows on Leg's row
   and tab, and `Edit in place` shows the draft again.
6. Leg's own tab already open with a draft: editing in place shows the
   same draft, and Accept in place writes one change Undo takes back in
   Leg's tab.
7. Cancel in place: the committed source comes back, no change written.
8. The app restarted with a kept draft: the Assembly opens outside
   editing in place, the draft comes back under Leg.
9. An override that makes a step of Leg fail: the failure shows for Leg
   2 only, the other placements build.
10. Leg 2 deleted in another tab while in place: the tab goes back with
    the notice, the draft stays under Leg.
11. The same with an inline part, "Leg (in Table)".

## 8. Debug driver

In an Assembly tab `msg partinplace:<n>` edits the n-th instance in place,
counting instances from 0 as `msg partopen:<n>` does, and `msg
backtohost` goes back. `dump` names the instance edited in place, the
override each placement previews with, the Parameters notes of the
edited part and whether a kept draft waits under the source.

## Left to the implementation

How dimmed the dimmed parts draw, the order of the placements named in a
Parameters row after the edited one, and when each placement's preview
rebuilds while a value is typed.

## Left out

Editing a placed assembly in place, references from a part into other
parts of its assembly (a later contract of its own), editing several
parts at once, and an override of one placement typed in place.

## Changes to other specs

- `document-kinds.md` section 4 points here and keeps only the
  interfaces (changed with this spec). Once built, section 5's instance
  row menu gains `Edit in place`.
- `ux-core.md` section 3.2: the One part row of an Assembly gains `Edit
  in place` after `Open`.
- `assembly.md` section 11: what the part's own tab shows stays, editing
  in place shows the overrides as in section 3 here.
- `docs/debug-driver.md`: the messages of section 8.

## Open points

Ordered by how much an implementer is blocked without the answer. "Blocks
step 56" marks those the first step that builds the UI (plan step 56)
needs. None blocks step 55, the two plugin chains in one viewport.

1. A placed assembly. Blocks step 56. Proposal: `Edit in place` greyed
   with "Open Pedestal to edit its parts in place". Alternative: edit a
   part inside a placed subassembly in place from the outer assembly.
2. A placement whose overrides make a step fail. Blocks step 56.
   Proposal: the Design tree shows the step errors of the edited
   placement's build, with "Leg builds with its own values." in the
   step's status. Alternative: the Design tree shows the source's own
   build, and only the view and the Parts row show the placement's error.
3. A step dialog's number that reads an overridden parameter. Blocks step
   56. Proposal: the field shows the source's value, which it edits, with
   "Leg 2 uses 820 mm" under it, while the view draws 820 mm.
   Alternative: the field shows the placement's 820 mm and is greyed.
4. The edited placement while a joint re-solves on the previewed
   geometry. Blocks step 56. Proposal: it moves with its joint, the
   camera stays. Alternative: it stays put while in place and the joint
   shows its error until Accept.
5. A placement hidden in the assembly. Proposal: `Edit in place` is
   offered and the placement shows while edited, hidden again on Back.
   Alternative: greyed with "Show Leg 2 to edit it in place".
6. Esc. Proposal: Esc never leaves editing in place, only Back does.
   Alternative: an Esc with nothing left on the ladder goes back.
7. The camera on entering. Proposal: it stays where it was, the edited
   part sits where it sat. Alternative: frame the edited part.
8. Back on Compact and Phone. Proposal: the `‹ Table` button in the
   bottom row of section 6. Alternative: only the drawer's title box.
9. Measure in place. Proposal: Measure takes picks on the dimmed parts as
   well, since it writes nothing. Alternative: Measure only on the
   edited part.
10. Export in place. Proposal: Export exports the source part with its
    own values, as from its own tab. Alternative: Export exports the
    assembly.
11. The kept draft mark. Proposal: also on the placement's row in the
    Parts panel. Alternative: only on the source part's row and tab.
