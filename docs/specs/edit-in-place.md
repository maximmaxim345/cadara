# Editing a part in place in its assembly

Status: specified in step 54 of the foundations plan, built in step 56.
Replaces the description of editing in
place in `document-kinds.md` section 4 ("Nested workspaces"), which keeps
the interfaces.

Scope: editing a placed part with the Part's tools inside the Assembly
tab, also one inside an assembly it places, the rest of the assembly
see-through around it, how the part's values and
each placement's overrides show while editing, previews of every
placement, and going back to the assembly.

Builds on: Part and Assembly documents, inline parts and tabs
(`document-kinds.md`), placements and their parameter overrides
(`assembly.md` section 11), drafts, Esc, Undo and previews (`steps.md`),
kept drafts and the recovery file (`saved-format.md` section 7), the
Parameters panel (`design-panel.md`), the suggestion bar and screen sizes
(`ux-core.md` sections 3 and 5), builds in the model cache
(`background-rebuild.md`), stable names and repaired picks (`naming.md`),
Undo per session (`history-semantics.md`), History (`history.md`) and
branches (`branches.md`).

Decided by the owner on 2026-12-18: 7.1A ("Add Edit in place to the menu
and selection actions. Keep double-click opening the source tab."), 7.2A
("Show both values, edit the source and explain which placements follow
it.") and 7.3A ("Keep the draft and return to the committed assembly.").
Decided in the approved plan (decision 45): the user edits the source
part, previewed under each placement's overrides, and a part references
nothing outside itself. Decided by the owner in the review of this spec:
a part has one draft, shared by its own tab and every placement it is
edited at (section 4).

The open points of this spec were decided in step 56 as they were
proposed. Where building one showed a nearer fit, the section says so
under "Departures".

## 1. Entering

- The instance row menu of the Parts panel has `Edit in place` after
  `Open`, and the suggestion bar for one selected part has it before `Open`
  (7.1A, Departures).
- In the view a double click or double tap on a part edits it in place, as
  in Fusion and Inventor. A right click or a long press on it opens its menu
  (section 1.1), which starts with `Edit in place` and `Open`.
- `New part` starts in place too, so its first sketch is drawn beside the
  parts it has to fit.
- `Open` and a double click on the row still open the part's own tab.
- It works for a placed Part document and for an inline part alike.
- `Edit in place` is greyed with its reason:
  - on a placed assembly: "Pick a part of Pedestal to edit it in place",
  - while the Assembly has a draft open, like `Move` and `Ground`,
  - on a placement whose source is missing, with the reason its Parts row
    shows,
  - where the project shows read only (an earlier state in History,
    `history.md`, or a guest with `View only` access in a live session):
    the reason that greys every writing tool there.
- On the suggestion bar the greyed tile gives the same reason as its tip, and
  a double click says it as a notice. While a dialog, a field, the Measure,
  Section, Interference or Export panel or a comment on a phone is open, a
  double click is two clicks, and so it is with Shift or Ctrl held.
- A double click and the menu take the part a click takes, also at an edge,
  where the edge of a part in front wins over the face behind it
  (`picking.md`).
- A copy a pattern places leads to the part it copies: its menu says "Edits
  the original, Leg", and a double click on it edits Leg and says so in a
  notice.
- A part inside a placed assembly is edited in place too, however deep it
  lies, with the assembly on screen around it. The Plinth of the Pedestal in
  Desk lamp: a double click on it in the lamp edits it at once, and its menu,
  the menu of its row and the suggestion bar have `Edit in place` like those
  of a part the lamp places itself. The change is the Plinth's own, so every
  Pedestal shows it, and its placement and overrides stay those the Pedestal
  sets. A Plinth in a copy a pattern places of the Pedestal leads to the
  Plinth in the Pedestal it copies, with the same words.
- `Open Pedestal`, after `Open` in the menu and on the suggestion bar, opens
  the assembly the part lies in with the part selected, to move or join it.
  Where that tab already edits another part in place, it goes back to its
  assembly first, keeping the draft (section 5). Where a dialog or a tool that
  picks is open there, nothing is selected and a notice says what to close
  first. A part hidden there is selected, and a notice says that it is hidden.
- A placement hidden in the assembly is offered too. It shows while it
  is edited and is hidden again on Back.
- A placement whose overrides keep the part from building is offered
  too, since editing in place is where its failure is seen and fixed. It
  opens at the placement it was last solved at, and the Design tree
  shows the failing step.
- Entering keeps the Assembly tab. Its camera, selection, open panels and
  where the Parts panel was scrolled are put aside for Back (section 5).
- The camera stays where it was: the edited part sits on screen where
  its placement sat.

### 1.1 The menu of a part in the view

- It opens at the press, headed by the part's name: `Edit in place` and
  `Open`, then `Hide`, in place of the eye of its row, and the other entries
  of the part's row in the Parts panel (`assembly.md` section 5), and for a part inside a placed assembly those
  of its row there (`assembly.md` section 16). `Rename` opens the Parts
  panel, where the name is typed.
- Below a line, a part inside a placed assembly has one entry per assembly
  around it, "Pedestal", with that assembly's row menu as its submenu.
- `Select other`, the last entry, holds the pick list (`picking.md`): the
  face in front, the edges near and whatever lies behind.
- The part the menu is about shows its edges in the hover color.
- The release of a press held for the menu runs the entry it lands on, as in
  the pick list. A release beside the entries or within 12 px of the press
  leaves the menu open.
- It closes when the part is gone, as when someone else deletes it.
- The arrow keys and Enter work in it as in every menu (`steps.md`, Menus).
  Without a mouse the row's menu has the same actions.
- With a dialog or a tool that picks open the press opens the pick list alone,
  and so it does where no part lies under the pointer.

## 2. What the tab shows

- The shell's title box reads `‹ Back to Table` above the part's name,
  "Leg", with "Leg 2 in Table" in small type below: the source part,
  then the placement being edited. Inside a placed assembly the small type
  names each assembly on the way, "Plinth in Pedestal in Desk lamp", and Back
  goes to the lamp in one step.
- The header holds the Part's toolbar groups, and the history group is
  the Part's: Undo and Redo step the source part's history, its draft's
  while one is open (`steps.md`, Undo).
- `History` in the title menu is greyed with "Go back to the assembly
  first": the assembly's History and the part's open from their own tabs.
- The left column holds the source part's Design, Parts and Parameters
  panels, the same as in its own tab.
- The view draws the edited placement as the Part's tab draws the part,
  where the placement sits in the assembly, with this placement's
  overrides in effect: with a draft open on an early step, only up to
  that step, as in the part's own tab. The rest of the assembly draws
  see-through around it (section 2.1), in a pale blue gray whatever its
  materials are. Every other placement of the same part draws that way
  too, with the draft's whole
  result under its own overrides (section 3.1).
- The edited placement is hidden from the assembly's own drawing while in
  place, so it never shows twice. This hide lives in the tab's session,
  never in the user's saved hidden parts, so parts hidden in the assembly
  stay hidden and entering or leaving never changes which parts the
  assembly hides.
- Picks land in the part's own coordinates: a sketch on a face of Leg 2,
  a hole's position and a datum's offset read as they do in Leg's own
  tab, wherever and however turned Leg 2 sits.
- A pick names its face, edge or vertex in Leg 2's build, which can hold
  faces the source can't build: with Leg 2 overriding a pattern count
  from 2 to 4, a face of the fourth copy exists only there. The source
  check of section 3.1 resolves the pick in the source too, and the
  dialog says what it found there before Accept (section 3.2).
- Steps pick only on the edited part, also where another part lies in front
  of it (section 2.2). The other parts are there to see,
  and no step can pick, project or reference them, since a part
  references nothing outside itself. A click that hits only another part
  does what a click on empty ground does: it clears the selection. A
  notice says why nothing was picked: "Leg 2 is only shown. A part can't use the
  faces of other parts, so type the size or use a parameter of the assembly.", a
  copy of a pattern by its own name, "Bolt #2". For a part edited inside a
  Pedestal the notice names the part clicked where it lies in the same
  Pedestal, "Collar", and the whole assembly elsewhere, "Pedestal 2". It comes once for each part until
  editing in place ends, and not for a click that took something else, like an
  axis, or emptied the selection of a sketch.
- Measure takes picks on the edited part only, like the steps
  (Departures).
- The camera works as everywhere: orbit, pan, zoom, the view cube and
  `View ▾`. It works in the part's own coordinates, with the part where
  its placement sits, so `View ▾` Top looks down the part's Z.
  Saving and recalling a named view works on the part's own views, as in
  its own tab, and Back shows the Assembly's again.
- The light follows the assembly: a part lights as it did in the
  Assembly a moment before, its placement turning the light into the
  part's axes. In the ray traced view the studio floor and the shadows
  on it lie where the Assembly has them, under all of its parts. The view cube follows the part's own axes, as in its own
  tab (Departures).
- Export exports the source part with its own values, as from its own
  tab.
- The part's comments show and new ones go to the part (`comments.md`
  section 4.2).
- The Design tree shows the step errors of the edited placement's build.
  A step that fails only there says "Leg builds with its own values." in
  its status.

### 2.1 Seeing the part through the others

- The edited part always shows, also inside a closed housing, in its full
  color with its own edges, handles, sketch and highlights over everything
  around it.
- Beside it the other parts draw in a pale blue gray, with their edges in a
  thin gray blue. The ground grid shows through them.
- Of a part in front of it only the edges show, as very faint lines across
  it, under its own edges. So thirty parts in front veil it no more than one,
  also where their edges lie over each other.
- A reference image of the edited part covers the other parts as its opacity
  says, and their edges cross it as faintly as they cross the part, whether
  they lie in front of the image or behind it. So it can be traced, and the
  others can still be told. While an image shows, the faint lines also cross
  the part's own edges.
- A part hidden by another one, like a gear in a closed gearbox, shows its
  edges as the same faint lines, so its place can be told. What lies behind
  the edited part stays hidden by it, however far the view is zoomed out.
  The edges of a part that touches its face show there unbroken.
- A section cuts the other parts like the edited one, without hatching them.
- It is the same in the ray traced view, on the web and at any depth of
  placed assemblies.
- There is no setting for it. To see the other parts solid, go back to the
  assembly, and to have one out of the way hide it there with its eye
  (`assembly.md` section 5).

### 2.2 What the pointer takes

- A hover, a click, a box selection, a snap and the Project tool of a sketch
  take the edited part alone, as if the others were not there. A part in
  front never blocks them.
- Only a click that hits nothing of the edited part looks at the others, to
  say in a notice whose face it was (section 2).

## 3. Values and overrides

- Editing in place changes the source part (7.2A). A value typed into a
  step, a sketch or the Parameters panel is the part's own and holds in
  its own tab and at every placement that doesn't override it.
- Changing the source keeps every override. With Leg placed four times
  and Leg 2 overriding `length` with 820 mm, changing `length` from 680
  to 740 mm previews 740 mm on Leg 1, 3 and 4 and keeps 820 mm on Leg 2,
  whichever of the four is edited in place. Changing `width` to 80 mm
  changes all four.
- To change one placement only, the Assembly's `Parameters` row action
  stays the way (`assembly.md` section 11), after Back.
- Exports and thumbnails keep the committed model while a draft is open.

### 3.1 What the draft builds

- While a draft is open in place, the part is built as if the draft were
  accepted: the draft's step in place of the committed one, or inserted
  where it goes, and every step after it built again, to the part's end.
  Editing Leg's first sketch in place still gives every leg its Extrude,
  so the joints keep the solids they attach to.
- That build is made once with the source's own values, the source
  check, and once for each distinct set of overrides among the part's
  placements in this assembly. Placements whose overrides change nothing
  share the source check's build, and placements with equal overrides
  share one, as the model cache keys overridden builds today
  (`assembly.md` section 11, Builds). With Leg 2 overriding `length` and
  Leg 1, 3 and 4 overriding nothing, Leg builds twice to its end.
- The placements are those of every assembly the assembly on screen places,
  at any depth. An assembly without the part keeps its committed build.
- The joints solve on those results, every placement as the draft would
  leave it, those of a placed assembly first. The edited placement draws only up to the draft's step
  (section 2), and sits where the joints place its whole result.
- When the joints move the edited placement, it moves on screen with
  them and the camera stays, so the rest of the assembly stays put.
- What it costs: for every change of the draft the build reads (a typed
  value, a pick, a handle drag), one build to the end per distinct set of
  overrides plus the source check, besides the edited placement's own
  build up to the draft. Only the last walk of a part keeps its steps for
  the next one (`background-rebuild.md`, Left out), so an overridden
  build replays the part from its first step each time.
- These builds run like an assembly's sources: natively on their own
  threads, on the web in the Web Worker (section 6). Each placement keeps
  its last result until its new one lands, and the joints solve again
  once every result they need has landed, the assembly showing its last
  solve meanwhile (`background-rebuild.md`).
- An error badge shows on each placement whose result fails, with the
  reason as its tip, as for a failed override (`assembly.md` section 11).

### 3.2 What the dialog says before Accept

The dialog's status block (`steps.md`) shows the edited placement's own
errors and warnings as the part's own tab would. Under
them it shows what the other builds of section 3.1 found that the edited
placement's build did not, before Accept:

- An error the source check has: the step's usual error after "With
  Leg's own values:". Leg 2 overrides a pattern count from 2 to 4 and a
  new sketch sits on a face of the fourth copy, which the source can't
  build: "With Leg's own values: The face this step uses is no longer in
  the model. Pick another plane or face.", with Pick again.
- A pick the source check repaired (`naming.md` section 10): "With Leg's
  own values: a pick was repaired, check it.", with Pick again. Hovering
  the line, or a tap on touch, draws Leg with its own values at Leg 2's
  place with the repaired face hovered, until the pointer leaves or the
  next tap. Looks right is not offered there, since it would store the
  source's face for every placement. Leg's own tab shows the repair as
  it shows any.
- A placement whose result fails: "With Leg 4's values: Fillet 1
  fails.", with the reason, as its badge's tip says it. A placement that
  failed before the draft was opened keeps its line in every draft, also
  in one that changes nothing. The block names at most three placements
  this way, one line each, and counts the rest in one line: "And 2 more
  placements fail.".

Pick again picks on the edited placement again. None of these lines
greys Accept: after Accept the source's errors show in Leg's own tab and
the placements' badges stay, as for any committed step.

### 3.3 The Parameters panel

- Values show in the units of the source part. For an inline part those are
  the Assembly's (`design-panel.md`, Units of a document).
- Each row shows the source's expression and its value with the unit, in
  the field that edits it, like any number field ("= 68 mm" for an
  expression).
- Under the field the row lists the placements in this assembly by the
  value the parameter takes there, the edited placement first, marked
  "(this one)", each with its value and unit:
  - A placement that overrides the parameter shows its override: "Leg
    2 (this one) uses 820 mm", an expression with its value as
    `assembly.md` section 11 shows it ("uses `height * 2` = 900 mm").
  - A placement whose value differs only because it overrides a
    parameter this one reads names that parameter. With `width = length
    / 10` = 68 mm in the source and Leg 2 overriding `length` with 820
    mm: "Leg 2 (this one): 82 mm, from its `length`".
  - A placement outside the assembly that places the edited one names its
    own: with the Plinth edited inside the Pedestal and placed by the lamp
    too, "Plinth in Desk lamp uses 90 mm". An assembly placed twice sets the
    same values at both, so its placements are listed once. The lines of
    section 3.2 name them the same way.
  - The placements that take the source's value are listed together:
    "Leg 1, Leg 3 and Leg 4: 68 mm", or "All 4 placements: 68 mm" when
    every placement does.
- So the row of `width` while Leg 2 is edited reads the field
  `length / 10` with "= 68 mm" (the source's), then "Leg 2 (this one):
  82 mm, from its `length`" and "Leg 1, Leg 3 and Leg 4: 68 mm", and the
  view draws Leg 2 82 mm wide.
- The values are those of the open draft. A value is never shown as the
  source's at a placement where it differs.
- A step dialog's number field that reads a parameter whose value
  differs at the edited placement shows the source's expression and
  value, which it edits, with the edited placement's value under it in
  the words of the Parameters row: "Leg 2 (this one) uses 820 mm", or
  "Leg 2 (this one): 82 mm, from its `length`". The view draws Leg 2's
  value.

## 4. Drafts, Accept and Undo

- A part has one draft, wherever it is edited (decided in the review):
  in place at any of its placements and in its own tab it is the same
  draft, with the same dialog, values and draft history. Opening the
  part's tab while editing in place shows that draft there too, and no
  second draft of the part is ever made.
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
  as any kept draft does, and on the Parts rows of every placement of
  the part, since the draft is the part's and every placement previews
  it, also when the draft was opened in the part's own tab. `Edit in
  place` on any of its placements, or opening the part's tab, shows the
  draft and its dialog again.
- Esc keeps its ladder in place (`steps.md`, Esc) and never leaves
  editing in place on its own. Only Back does.
- Switching to another tab and back returns to editing in place.
  Closing the tab or the app keeps the open draft like any other
  (`projects.md`, Document tabs), and the Assembly opens again outside
  editing in place.

### 5.1 A placement removed, or the part deleted

Removing one placement leaves the part and its draft. Deleting the part
takes the draft with it.

- Inside a placed assembly every step of the way counts. When the Pedestal is
  removed from the lamp the notice names it, "Pedestal was removed, so editing
  in place ended.", and when its document is deleted, "Pedestal was deleted, so
  editing in place ended.". When something else takes its place in the lamp,
  as after a merge, it reads "Pedestal was replaced, so editing in place
  ended.". When the Pedestal is moved, the part goes along as
  when its joints move it (section 3.1).

- When Leg 2 is removed while it is edited in place (an Undo of its
  insert on the project page, a merge, another person's change), the tab
  goes back to the assembly with "Leg 2 was removed, so editing in place
  ended.". A tab that is not on screen then says it once it shows again. A
  name being typed there stays in a notice (`sessions.md` section 4). An
  export of the part that runs goes on (`export.md`). An open draft stays with Leg as a kept draft, and editing in
  place at another placement or Leg's own tab takes it up again. An
  inline part whose last placement goes stays in the assembly unplaced
  (`document-kinds.md` section 3), its draft with it.
- Deleting the part removes the source that holds the draft: Delete of
  the inline Leg on the project page, which takes every placement and
  the joints on them (`document-kinds.md` section 3), Delete of a placed
  Leg document, or an Undo or a merge that takes the part away.
  - When the part has an open draft, the delete confirm says so after
    what goes with it: "Delete Leg? Leg 1, Leg 2, Leg 3, Leg 4 and
    Revolute 1 go with it. Its unfinished edit goes too."
  - A tab editing it in place goes back to the assembly with "Leg was
    deleted, so editing in place ended.", and with an open draft also "Its
    unfinished edit comes back if the deletion is undone."
  - Undo of the deletion by whoever made it (Ctrl/Cmd+Z on the project
    page, where deleting is undone) brings back Leg with its placements
    and joints, and its open draft with them while the project has
    stayed open on this device (a tab of it or its page): the draft
    lives in the session of the device that opened it, which keeps it
    for the data until the project closes.
  - The recovery file keeps only drafts of data the project holds
    (`saved-format.md` section 7), so once the project closes after the
    deletion that draft is gone, and so is the Undo, which belongs to
    the session that deleted (`history-semantics.md` section 7). Leg's
    accepted steps stay in the project's history: Table's History shows
    the assembly with Leg as it was before the deletion (`history.md`),
    and `Create branch from here` (`branches.md`) goes on from there. The
    unfinished edit was never accepted, so no history holds it.

## 6. Screen sizes, touch and the web

- On Compact and Phone the title box with `‹ Back to Table` sits at the
  top of the drawer (`ux-core.md` section 5.4), and a `‹ Table` button
  floats in the bottom row beside the panel button and the document
  switcher (`ux-core.md` section 5.5), clear of the sketch chip and a
  collapsed side sheet at the top left. An upright phone with the drawer
  open leaves the button out, since the drawer's title box holds Back.
  The switcher reads the part's name with its kind's glyph, "Leg", as the
  title box does, so the bottom row says what is edited and where Back
  goes.
- A long press on a part's row or on the part in the view opens its menu
  with `Edit in place`, a double tap on the part edits it, and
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
`length` with 820 mm. Leg's `length` is 680 mm and its `width` reads
`length / 10`. Each passes when the stated result holds.

1. `Edit in place` on Leg 2: the view shows Leg 2 at its placement and
   the rest see-through, the title box reads `‹ Back to Table`, Leg, "Leg 2 in
   Table", and the Parameters row of `length` reads "Leg 2 (this one)
   uses 820 mm" and "Leg 1, Leg 3 and Leg 4: 680 mm".
2. The same on Leg 1: the row of `length` reads "Leg 1 (this one), Leg 3
   and Leg 4: 680 mm" and "Leg 2 uses 820 mm".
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
10. Leg 2 removed while in place (another person's change): the tab
    goes back with "Leg 2 was removed, so editing in place ended.", the
    draft stays under Leg, and `Edit in place` on Leg 3 shows it.
11. The same with an inline part, "Leg (in Table)".
12. Leg's first sketch opened in place on Leg 2 and a dimension of it
    changed: Leg 1, 3 and 4 draw with their Extrude and every step after
    it, Leg 2 draws up to the sketch, the joint solves on the whole
    results, and Leg 2 sits where that solve places it. `dump` lists two
    builds to the end, one with Leg's own values and one with Leg 2's
    `length`.
13. The row of `width` while Leg 2 is edited: the field reads `length /
    10` with "= 68 mm", under it "Leg 2 (this one): 82 mm, from its
    `length`" and "Leg 1, Leg 3 and Leg 4: 68 mm", and Measure on Leg 2's
    width in the view gives 82 mm.
14. Leg with a pattern of 2 copies, its count a parameter Leg 2
    overrides with 4, and a new sketch made in place on a face of the
    fourth copy: before Accept the status block shows "With Leg's own
    values: The face this step uses is no longer in the model. Pick
    another plane or face." with Pick again, Accept is available, and
    after Accept Leg 2 builds the sketch while Leg's own tab shows the
    step's error. A pick the source repairs instead shows "With Leg's
    own values: a pick was repaired, check it." with Pick again and no
    Looks right.
15. Leg 3 overriding a fillet size that fails with the draft's values:
    the status block shows "With Leg 3's values: Fillet 1 fails." with
    the reason, and Leg 3's row has the error badge.
16. The inline Leg deleted on the project page while its draft is open
    in place: the confirm ends with "Its unfinished edit goes too.", the
    Table's tab goes back with "Leg was deleted, so editing in place
    ended. Its unfinished edit comes back if the deletion is undone.",
    and Ctrl/Cmd+Z on the project page brings back Leg, its four
    placements, the joint and the draft. The same deletion, the project
    closed and opened again: no kept draft of Leg remains.
17. A gear in a closed housing edited in place: the gear shows in its color
    through the housing, a click on it where the housing lies in front
    selects its face, and the gears beside it show faint edges.
18. The same with thirty parts around it: the gear keeps its color, and only
    faint lines cross it.

## 8. Debug driver

In an Assembly tab `msg partinplace:<n>` (or `msg embedpart:<n>`) edits
the n-th instance in place, counting instances from 0 as `msg
partopen:<n>` does, and `msg partinplace:<path>`, like `1/0`, a part inside
a placed assembly. `msg backtohost` goes back. `dump` names the
instance edited in place, and once built the
override each placement previews with, the builds to the end the open
draft runs (Leg's own values and each set of overrides) with their
errors, the status lines of section 3.2, the Parameters notes of the
edited part and whether a kept draft waits under the source.

## Left to the implementation

The strengths of the see-through parts and their edges, the order of the placements named in a
Parameters row after the edited one, and when each placement's preview
rebuilds while a value is typed.

## Left out

Editing a placed assembly in place, references from a part into other
parts of its assembly (a later contract of its own), editing several
parts at once, an override of one placement typed in place, and reusing
the steps before the draft in the builds of section 3.1 that have
overrides.

## Changes to other specs

- `document-kinds.md` section 4 points here and keeps only the
  interfaces.
- `ux-core.md` section 3.2: the One part row of an Assembly gains `Edit
  in place`, before `Open` (Departures).
- `assembly.md` section 11: what the part's own tab shows stays, editing
  in place shows the overrides as in section 3 here.
- `docs/debug-driver.md`: the messages of section 8.

## Departures

- The view cube follows the part's own axes, as in the part's own tab,
  not the assembly's: on a part its placement turns over it shows the
  side of the part the camera looks at, which is the side `View ▾` and
  the cube's faces turn to. On a copy its placement flips, the cube's
  labels can read upside down.
- `Edit in place` comes before `Open` in the suggestion bar's One part row.
  It was last at first, where most windows hid it behind `More`, and testers
  opened the part alone in its tab instead.
- Measure picks only on the edited part, not on the parts around
  it, and Interference checks only the edited part's own bodies. To
  measure or check between the part and the assembly, do it in the
  Assembly tab.
