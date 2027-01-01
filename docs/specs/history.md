# History of a document

Status: built in step 18 of the foundations plan, with the proposals of
open points 1 to 5, 7, 8 and 11 to 17 and the named views of 9 taken.
Not built yet:
- Measure's line naming the model on screen while another point builds
  (section 6). The view's tag names both points meanwhile.
- Who made a change (section 2), until the app knows users by name.
- A long press on a mark showing its tip (section 8).
- A pinch on the timeline with a touchpad (sections 4 and 8): a pinch
  zooms it with touch, and on macOS a touchpad pinch reaches only the
  view. Ctrl or Cmd with the wheel zooms it there.
- Present sections in the Views panel (section 6): in History they
  still take Edit and Delete, as temporary changes the present never
  sees.
- Local times on Windows and other desktops that are not unix (section
  2): there the dates, times and the export file name show UTC for now.
- Open points 6, 9 and 10: an inline part's tab and a moved Part show the
  marks the project's history gives them, and a change of the material
  library shows no mark.

Scope: History, a read only mode of a document tab that shows how the
document came to be on one timeline under the model, lets the user open
any earlier state, look at it, measure it, cut it and export it, and then
return to the present with nothing changed. Branches, `Create branch from here`
and the merge review are in `branches.md`.

Builds on: the document title menu (`design-panel.md`, `ux-core.md`
section 5.4), the suggestion bar and the tool gallery (`ux-core.md`
sections 3 and 5.3), Section and Measure (`section-measure.md`), Export
(`export.md`), framing (`framing.md`), background builds
(`background-rebuild.md`, `pending-nodes.md`), Undo and drafts
(`steps.md`), per user state and the recovery file (`saved-format.md`
sections 6 and 7), document kinds and inline parts (`document-kinds.md`),
screen sizes and touch (`ux-core.md` sections 1 and 5).

The owner decided on 2026-12-18:
- History opens from the title menu as a horizontal timeline under the
  model, in order of the changes (3.1C).
- An Assembly's timeline also shows changes to the parts and assemblies it
  uses, nested ones included, as hollow grey marks (3.2A).
- An earlier state allows navigation, Measure, a temporary Section and
  export of the model (3.3A).

The owner's review of pull request 373 on 2026-12-19 keeps the document
timeline and the read only preview as described here.

The owner's description with 3.1C adds dots, lines where changes crowd,
and grey for changes of used parts. The approved plan adds that a point is
a full log position shown with its time, that an earlier state shows only
committed changes, that browsing writes no entry, not even the camera, and
that there is no Restore (decision 21, step 18). Everything else is a
proposal: where the text below depends on one, it names the open point.

## Before History

- The project kept every change in its log, and the user could only undo
  and redo, per tab (`steps.md`, Undo). Nothing showed the history.
- A view replayed up to a position of its log still carried today's open
  drafts. History opens a read only copy of the project at a log key
  (`Project::read_only_at`, `crates/project/src/read_only.rs`) with no
  draft in it.
- Per user state (camera, sections, shown and hidden steps and parts) is
  stored as entries outside undo, and the list of edits already skips them
  (`saved-format.md` section 6).

## 1. Opening and leaving

- On Wide, `History` sits beside Redo in the toolbar. On every
  size the tool search finds `History` by its name and by "timeline", "version",
  "branch", "earlier", "changes", "previous version", "older version",
  "earlier version" and "version history". The tool comes before any matching
  how-to in search. The tool gallery lists it in the
  Document group, greyed with the same reason as in the title menu. In
  History neither lists it, since it is open.
- The title menu of a Part, an Assembly and an inline part tab gets
  `History`, after `Export` and `3D print` and before the separator above `Show in
  project`. It is there on every screen size, like the rest of the menu.
  While a sketch is open it is greyed with "Finish the sketch first"
  (open point 17).
  While a part is edited in place (`edit-in-place.md`) it is greyed with
  "Go back to the assembly first", since the tab is the assembly's.
- `History` puts the tab into History. The timeline (section 2) floats at
  the bottom of the view in the suggestion bar's place, and the suggestion
  bar hides while History is open (open point 2).
- The side panels hide as when the panel button hides them, and the title
  box with them, as it is part of them (`ux-core.md` section 5.1). The
  panel button shows them again, read only and as they were at the shown
  point (open point 1). Only this tab hides them: a tab in the present
  shows its own as before. On Compact and Phone the drawer that `History`
  was opened from closes and stays closed after `Return to latest`.
- "Read only" shows in a tag at the top left of the view (section 5), which
  stays at every point and size. While the panels show, the title box's
  small line reads "Read only" too, after the kind or "in Table" where there
  is one.
- History opens on the newest point, `Present`, showing the committed
  model of today (open point 5). Selecting a point shows the state right
  after that change.
- An open draft (a step dialog, a section being edited, an Assembly's
  Insert, Move or Joint) stays open but out of sight: its dialog and its
  preview leave the view, it takes no Esc, and nothing of it shows at any
  point, today's included. Opening History never accepts or cancels it.
- The camera stays where it was when History opened. Opening and leaving
  History never frame the scene.
- `Return to latest` in the timeline's top row leaves History. It reads
  `Close History` while the view shows `Present`, where it leads nowhere
  back, and keeps its width. The entry in the title menu reads the same.
  Esc leaves too once nothing else takes it (open point 14): the Esc ladder
  of `steps.md` first drops Measure's picks, closes Measure and Section and
  clears the selection, as in the present.
- Back in the present the tab is as it was before History: the camera from
  before History, the open draft with its dialog, values, picks and its
  own undo, the selection where it still exists, the shown and hidden
  steps, parts and sections, and the panels shown or hidden as before.
- Closing the tab or the app while in History saves nothing of it. The
  document opens in the present the next time, with its kept draft
  (`saved-format.md` section 7). Switching to another tab is open point
  11. Leaving the tab, closing it, a quit and a hidden browser tab save
  the camera from before History, where the user had moved it.

## 2. The timeline

```
 ┌──────────────────────────────────────────────────────────────────────┐
 │ Leg · Length 680 to 720 mm  ● Table ○ Used parts [‹] [›] Return to   │
 │ 17 Dec, 10:38 · Change 14 of 32                               latest │
 │ ──●────○──●──||||||──○───●──────○──┃──●──||||──○──●───────────○──●── │
 │ 16 Dec               17 Dec             18 Dec               Present │
 └──────────────────────────────────────────────────────────────────────┘
```

- One horizontal line, oldest change at the left, newest at the right,
  ending at `Present`. Each mark is one change, what one Undo takes back:
  a step accepted with all its edits, a sketch finished, a rename, a
  delete, a part inserted, a joint made. The document's creation is the
  first mark.
- Order follows the log, not the clocks of devices: two changes with the
  same time keep their order, and a device whose clock was wrong never
  reorders the timeline. The dates under the line and the times of the
  changes are local display labels.
- Marks:
  - A solid dot (`INK`, 9 px across): a change of this document's own data.
  - A hollow grey dot (9 px across, a 2 px `DIMMED_INK` ring on `PANEL`):
    a change of a part or assembly this document used at that time
    (section 3).
  - The marks after the selected one are pale, solid or hollow as before,
    since the view doesn't show their changes. They stay darker than the
    line, so a finger finds them.
  - Where marks crowd at the current zoom, a run of them draws as narrow
    lines (2 px wide, 16 px tall), dark or grey by the same rule, so a
    burst of activity reads as a dense patch. Zooming in spreads them back
    into dots.
  - A mark the pointer rests on draws larger.
  - The selected point: a vertical `ACCENT` blue line through the mark
    with a 12 px blue dot on it. Blue marks nothing else on the timeline.
- The line is grey, and paler after the selected mark like the marks there.
  Black draws nothing but the dots, so the eye stays on the model.
- Where half an hour or more passed without a change, the marks stand 28 px
  further apart and the line breaks between them, less where many such
  pauses would crowd the marks. How long a pause was changes nothing.
- A history of few changes starts at the left, under the description, with
  at most 240 px between its marks.
- Where the marks stand 96 px or more apart, each carries its change's name
  above it, without the numbers it set where the whole doesn't fit, and the
  selected one's in ink. A name that would run into another one's hides.
- The top row names the selected change in the size of a list's row, not as a
  heading: what it did, and in small grey type below it
  who made it, its date and time and "Change 14 of 32". Who made it shows
  once the app knows users by name (one id and display name per install,
  plan decision 19), and only the date and time until then. At `Present`, where
  History opens, the row names the timeline's newest change and says below
  it how to preview a change in place of the date. On a wide screen it says
  "Select a change to preview it. Close History to edit." On a narrow screen
  it says "Pick a change to preview." If the timeline has no earlier point,
  both sizes say "No earlier versions." At the end of another branch it reads
  "Present" there. In the short row of a Phone held sideways and the one
  beside or above a dialog it reads "Present" there. While `Present` and the newest mark differ,
  "Includes later changes of other documents" follows where a later change
  was made in another document, else "Includes later changes without a mark
  here".
- `Present` is a point of its own: the whole project as it is now, every
  document and folder included. While the project's newest change has a
  mark on this timeline, `Present` is that mark. Once a later change has
  no mark here (another document edited or created, a folder renamed),
  `Present` sits at the right end after the newest mark, and the two are
  different points. Edit Bracket, then create an unrelated Shaft: Bracket
  looks the same at its newest mark and at `Present`, but only `Present`
  holds Shaft, which `Create branch from here` takes (`branches.md` section 4).
- What it did says what was done, by the name the tip of Undo gives the
  change (`steps.md`, Undo) and in the past tense: "Added Extrude 1",
  "Edited Sketch 1", "Renamed to Bracket", "Deleted Fillet 2", "Inserted
  Plate", "Ungrounded Plate", "Length unit: Inches". Things go by the name they had right after
  that change, a deleted one by its last, so a later rename changes only its
  own mark. Numbers it set follow with their unit:
  "Added Extrude 1 · Depth 8 mm". An edit that set numbers says so by the
  numbers alone: "Extrude 1 · Depth 8 to 12 mm". An Undo or Redo mark
  names what it took back or brought back: "Undo Extrude 3", "Undo deleting
  Fillet 2", and the same way for a change made on the Projects page:
  "Undo deleting Bracket". A grey mark starts with the name of the part or
  assembly it changed, an inline part by its own name and not that of the
  Assembly holding it, followed by the name the same change has on that
  part's own timeline: "Leg · Length 650 to 680 mm", "Part 1 · Added
  Extrude 1".
- The values a change set show as "from to", a new number's alone and a new
  one that is 0 not at all:
  - In a Part, the numbers of the one step it changed, a sketch's distance
    from its plane and its dimension where it changed one, and the one
    parameter whose value it set ("Length 650 to 680 mm"). A dimension that
    the sketch shows as a diameter is one here too ("Diameter 6 to 8 mm").
  - In an Assembly, a joint's offset and angle, a moved part's position
    where the change set one or two of its numbers, as typing does and a
    drag doesn't, and the one parameter whose value it set.
  - Two numbers show, more only as "and 3 more". A change of several steps,
    joints or parts at once names none.
  - An Undo or Redo gives the values it went back or on to: "Undo Length ·
    680 to 650 mm". A parameter renamed and set at once reads "Renamed to
    Width · 680 to 700 mm".
  - The unit shows once, a degree sign at each: "Angle 30° to 45°".
  - They are the values the numbers had then, also where an expression
    makes them.
  - In a long history the names and numbers of the selected change, those
    around it and those with a name over their mark fill in first, any other
    once it comes into view or the pointer rests on it.
- Under the line, the dates ("Today", "Yesterday", "Tue 15 Dec", in another
  year "15 Dec 2025"), the time where work went on after a pause and at each
  mark as the user zooms in, and on a single line `Present` at the last mark.
- Under the line, a row of buttons holds `Create branch from here`, and once the
  project has two branches the branch menu before it. When previewing
  another branch it also offers `Switch to Tall` and `Review merge into Main…`
  (`branches.md` section 2).
- At the right end of that row a legend names the marks: a solid dot with
  the document's name, cut short past 120 px, and where the timeline has
  them a grey dot "Used parts", a diamond "Branch start" and a square
  "Merge". It hides where the buttons leave it too little room, and on
  Phone (section 8).
- A mouse pointer resting on a mark shows its description and time as a
  tip, in place of the names it lies over.

### While the changes are read

Reading the changes of a large project can take seconds (`architecture.md`
section 5, debt 1), so nothing waits for it:

- History opens at once: the tag, the buttons and the project as it is now
  show, `Present` is selected, and "Reading the changes…" stands in small
  grey type where the line will be. The timeline has its full height from
  the start, with room for the row of each branch, so nothing moves when the
  line comes. The branch menu, the legend and the button to resolve
  conflicts come with it.
- Changes read within 0.1 s show with the first frame, without that text.
- Everything else works meanwhile: the camera, the panels, Measure, Section,
  Export, `Create branch from here`, which takes `Present`, Esc and leaving
  History. `‹` and `›` are grey and the keys that step do nothing.
- The line always shows the whole history up to one state of the project,
  never parts of two. A change made while a line is read doesn't start the
  reading again: that line shows once it is read, then the next one is, so
  steady edits of somebody else never keep the line away. While the first
  one is read the view shows the new present.
- A line that lacks changes stays with its selection, zoom and scroll until
  the next one is read. Once it lacked some for 0.1 s, "Reading new
  changes…" follows the time in the top row. Every point on the line can be
  picked meanwhile. Whoever picked none since History opened stays at
  `Present` until a line holds every change.
- `Create branch from here` at `Present` takes the whole project as it is
  then, with changes the line still lacks.
- Settling a conflict at `Present` shows the chosen value at once, also after
  the review closes. The button to resolve conflicts hides until the next
  line counted those left.
- Leaving History drops what is still being read.
- In a browser the page reads for 12 ms per frame and draws in between, so
  the same takes longer there.
- Should the changes not be readable, also later ones, History closes with
  "History could not read the changes of this project."

## 3. Which changes show

- Solid: every change of this document's own data, made from any tab.
- Grey: every change of a part or assembly an Assembly used at that time,
  directly or inside a placed assembly at any depth.
  - Once per change, even when the part is placed four times or reached
    through two sub-assemblies.
  - Only while it was used: from the change that placed its first
    instance to the change that removed its last. Earlier changes of a
    part placed later, and changes after its last instance went, don't
    show.
  - Changes of an Assembly's inline parts, and whether a hidden instance
    still counts as used: open point 4.
  - An inline part's tab and the Assembly parameters its numbers read
    (`assembly-parameters.md`): open point 6.
  - The project's material library (`materials.md`, a draft): open point 9.
- Not shown:
  - A change after which the document or the inline part did not exist: a
    delete that was undone later, or the Undo of its creation before a
    Redo. The Undo of the delete shows.
  - The camera, sections, shown and hidden steps, parts and instances, and
    every other per user state (`saved-format.md` section 6).
  - Saving, updating, renaming and deleting a named view
    (`named-views.md`), which change no model.
  - Drafts and their own undo steps: only what was accepted is in the
    log.
  - Changes of other documents the document doesn't use, and of the
    project's folders.
- Undo and Redo: open point 3. One with nothing left to take back or
  bring back writes nothing. Earlier versions wrote an entry for it, which
  is no change here: it has no mark and no part in where `Present` sits.
- A Part made by `Move to own document`: open point 10.
- Merges between branches: `branches.md`.

## 4. Moving through history

- A press on the timeline selects the nearest mark, and dragging along it
  moves the selection from mark to mark, with a mouse, a touchpad or a
  finger. The view follows (section 5).
- `‹` and `›` in the top row, on a Phone held upright at the ends of the
  line (tips "Previous change" and "Next change"), step one change, also
  inside a dense run, so every change is reachable however far the timeline
  is zoomed out. `‹` greys at the first change, `›` at `Present`. Where `Present` and the newest mark differ (section
  2), `›` on the newest mark goes on to `Present` and `‹` from `Present`
  comes back to it.
- The Left and Right arrow keys step like `‹` and `›`, Home goes to the
  first change and End to `Present`, while no field takes typing. Tab reaches
  the button that leaves History too. Once Tab has brought the keyboard's ring
  into the timeline, Left and Right move the ring instead, until Esc takes it
  away.
- Over the timeline the wheel and a touchpad's sideways swipe scroll it
  sideways, and Ctrl or Cmd with the wheel and a pinch zoom it around
  the pointer. Dragging the selection past either end of what shows
  goes on from mark to mark while the pointer is held there, faster the
  further out it is, up to the edge of the window, and scrolls the line
  along. Over the view, gestures navigate the camera as usual
  (`ux-core.md` section 1).
- Stepping or dragging never waits for a build: the view keeps the model
  it shows until the selected point's model lands, and a press or drag
  builds only the point it rests on for 0.12 s or ends on
  (`background-rebuild.md`). The view's tag
  names the point on screen meanwhile (section 5). A point looked at before
  shows at once, also under a drag, until the last tab of the project leaves
  History. The points looked at longest ago build again once more than 96
  models, or more than about 384 MB of them (128 MB on the web), are kept
  in all projects.

## 5. What the view shows

- The whole project as it was right after the selected change: this
  document and every part and assembly it used then, with their
  placements, joints, overrides, parameters and inline parts as they were
  at that same point. An Assembly never shows a part's newer state under
  an older placement.
- Only committed changes: no open draft of today, the user's or anyone
  else's.
- Which sections cut and which steps, parts and instances show when a
  point opens: open point 7. They stay the same from point to point, so
  what is hidden also starts unchecked in an export of any point
  (`export.md`).
- The point is a position in the log, not a time: a change made in
  another tab while History is open adds its mark at the right, and the
  selection stays where it was.
- Builds work as for the present: a point that takes long names its step
  in the build notice and offers Stop (`pending-nodes.md`), and a step
  that failed then shows its error then. Stop ends the build of the whole
  point, "Stop keeps the point on screen.", and leaves no step out, so
  the present builds as if History had never been open, even when the point
  waits behind another document on the web. Selecting the
  point again builds it again.
- Until the selected point's model lands, the view keeps the model on
  screen, which belongs to the point shown before, or to a point passed on
  the way whose build was under way and landed meanwhile. Everything that reads
  the view reads that model, as in the present (`pending-nodes.md`, What
  the user sees): picks, the pick list, Measure and the caps of a Section.
  Export waits for the selected point's model (section 6).
- A tag at the top left of the view names the point whose model is on
  screen, so a screenshot says what it shows: "Read only" with that
  point's date and time, or "Read only · Present". While the selected
  point's model still builds, the tag names the point on screen first and
  then the one building: in Table, with Leg at 680 mm on screen and an
  older point with Leg at 650 mm selected, "Read only · 18 Dec, 09:12 ·
  Building 17 Dec, 10:38". In the frame the selected model shows, the tag
  reads "Read only · 17 Dec, 10:38". A selected point that fails shows
  its own model with its step errors and its own date. Where no model of
  it came to be, since its build was stopped or failed as a whole, the
  model on screen stays and the tag keeps its date: "Read only
  · 18 Dec, 09:12 · 17 Dec, 10:38 did not build". The tag carries a clock,
  in the blue of the selected mark while the view shows or waits for an
  earlier point and in ink at `Present`. On Wide and Medium
  the tag sits right of the floating panel button, on Compact and Phone,
  where that button floats at the bottom left, at the top left itself.
  Where the panels and a floating dialog leave no room for it beside the
  view cube, it sits below the cube and its buttons.
  The merge review's tag takes its place while the review is open, and the
  timeline is hidden (`branches.md` section 6).

## 6. What works in History

- Navigation: orbit, pan, zoom, the view cube and its `View ▾` menu,
  `Fit` (into the area above the timeline, which framing counts as
  covered like the suggestion bar), and `Ray traced`, which changes only
  the view (`ray-traced-view.md`). The views the document had at the
  point recall (`named-views.md`), which moves only this temporary view
  with its eyes, sections and exploded view.
- Selection of faces, edges and bodies, and the pick list, for Measure and
  Section. It is temporary and ends with History.
- Measure (`U`), as in `section-measure.md`, on the model on screen.
  While that model is another point's than the selected one (section 5),
  a line above Measure's values names it like the tag: "Measured at 18
  Dec, 09:12. 17 Dec, 10:38 is still building." Once the selected point's
  model shows, the line goes and the values read that model.
- Section (`V`) opens a new section on the shown model. Accepted, it cuts
  the view until History ends and is never saved. Sections made in History
  list in the Views panel while the panel button shows the panels, and
  they are the only rows there that take Edit, Show or Hide and Delete. A
  section draft open in the present stays hidden, and `V` opens a second,
  temporary one.
- Export: the Export dialog of the title menu and the history group
  exports the shown model as STEP, STL, 3MF, OBJ or DXF, by the rules of
  `export.md`, including its refusal while the model still builds ("The
  model is still building. Export again once it shows."). Its file name
  is open point 13. `Export project…` on the project page always writes
  the whole project with its history, whatever a tab shows.
- Where the toolbar shows (Wide, Medium, Compact), it holds only the tools
  that work here: Export and 3D print, then Select, Section and Measure, and in a
  document with two parts Interference. Export stays in the toolbar while
  there is nothing to export or the model still builds, greyed with its
  reason. `All tools` has nothing to add and goes, Search stays. On Phone,
  which has no toolbar, `Tools` floats at the right above the timeline
  (section 8) and opens the tool gallery (`ux-core.md` section 5.3) with
  only the tools that work.
- Interference: open point 8.
- The eyes of the exploded views in the Views panel show the parts of the
  Assembly apart and together (`assembly.md` section 12). It opens together, and what shows
  apart ends with History. The slider, Play and `Put together` are not
  there, a second press on the eye puts the parts together.
- Everything that writes the project is greyed, with the tip "Leave
  History to edit this document.": `Rename`, `Move to own document`, the
  units and `Duplicate` in the title menu, `+ Insert`, `+ Parameter` and an
  unplaced part's `Place`, the row menus' writing entries, double clicks that
  edit, Delete and every shortcut that edits. The bar and the rows of the
  Design tree don't drag, and a parameter's value opens no field. A shortcut,
  a double click, a double tap on the view or a two-finger tap that would
  edit shows the tip as a notice and changes nothing.
- An empty Part shows no planes to start a sketch on and no hint to click one
  in its Design tree, and an empty Assembly no `New part` and `Insert` in the
  view.
- Handles are hidden: a picked face offers no extrude arrow, a selected
  part no move gizmo and no joint handles, and parts and joints take no
  drag, since nothing there can change.
- Enter confirms only the questions about a branch in History
  (`branches.md` section 3): what else it confirms in the present (a
  dialog, a value field, a sketch tool, a delete) cannot be open there.
  Enter on a selected row of the Design tree would edit the step, so it
  shows the tip.
- `Show in project` and `Show assembly` work, and leave the tab as open
  point 11 says.
- Hiding steps, parts and instances: open point 7.
- There is no Restore. Going on from an earlier state is `Create branch
  from here` in `branches.md`.

## 7. History writes nothing

- Opening, browsing and leaving History add no entry to the project: no
  change, no camera, no section, no eye, no open branch, and it changes
  nothing the present builds to. The camera
  written when the tab is left later is the one from before History
  (`saved-format.md` section 6).
- The thumbnail never renders from a historical point.
- Autosave and the recovery file go on with live changes only: edits made
  in other tabs save as usual, and the kept draft of this tab stays kept.
- Other tabs of the project stay in the present and editable.
- Outside the project only the user's own hints change: dismissing the
  joint intro in an Assembly remembers that in the projects folder's
  library state, as it does in the present.

## 8. Screen sizes and touch

- Wide and Medium: the timeline floats across the bottom of the view, 16
  px from its edges, beside the left column while the panels show. The
  header keeps its height with only the tools that work (section 6).
- Compact: the same, with the floating panel button and document switcher
  riding on the timeline's top edge as on a bottom sheet (`ux-core.md`
  section 5.5).
- Phone held upright: the timeline runs the full width at the bottom like
  a bottom sheet, with the floating buttons on its top edge and `Tools`
  floating at the right in the place of Undo and Redo, which would never
  work here. The top row holds the description, one line that ends in an
  ellipsis with the date, time and place below it, and `Return to latest`
  beside it. `‹` and `›` stand at the two ends of the line, level with its
  marks, and the legend hides.
- Phone held sideways (open point 15): the same over the full width, the
  line without dates and names. `‹` and `›` stand before `Return to latest`
  in the top row, which has the width, since the low line right under it
  would put `›` against that button. While a side sheet shows, the top row
  stays beside it.
- While a dialog (Section, Measure, Export) shows as a
  bottom sheet, the timeline collapses to its top row above the sheet,
  and comes back whole when the dialog closes. On a Phone held upright the
  collapsed row holds `‹` and `›` before `Return to latest`, so stepping
  goes on beside Measure's values, and leaves the date to the tag.
- The buttons take the touch target sizes of `ux-core.md` section 5, 44
  px on Compact and Phone.
- Touch: one finger along the timeline moves the selection, a pinch on it
  zooms it, two fingers moving together scroll it. A long press on a mark
  shows its tip. Touch has no hover, so the selected change's description
  is always shown. On the view, a two-finger tap undoes nothing and shows
  the tip of section 6.
- Turning the phone or resizing the window keeps the selected point, and
  its mark in view.

## 9. Debug driver

Debug messages (`docs/debug-driver.md`, History):
- `msg history` opens History on the active tab, `msg present` leaves it.
- `msg historypoint:<n>` selects change n (1 is the creation, `present`
  the newest), `msg historyprev` and `msg historynext` step like `‹` and
  `›`.
- `msg historydrag:<n>` passes change n like a drag along the timeline, and
  `msg historyrest` lets go of it.
- `msg historyzoom:<factor>` zooms the timeline around the selection.
- `msg historytools` opens the gallery of `Tools` on Phone.
- `msg historyhold:<on|off>` keeps the changes from landing on the timeline,
  to look at what stands in for them (section 2).
- `dump` names the selected point (change n of N, its description and
  time, or `present`), the point whose model is on screen when that is
  another one, the log position of each and of `Present`, and lists the
  timeline's marks with their kind.

## 10. Acceptance

- In a Part, set Extrude 1's depth from 8 to 12 mm, add a Hole and start a
  Fillet draft. History shows three states with depths 8 and 12 mm and the
  hole count of each, none with the fillet. Return to latest shows the
  Fillet dialog with its values and the camera from before. History adds
  no entry to the log, camera entries included.
- The same with a quit while in History: the document reopens in the
  present with the Fillet draft.
- A section made in History cuts the shown point, is gone after `Return to
  latest` and writes no entry. A saved section of the present is unchanged.
- With History open, Delete, a step's shortcut key and a two-finger tap
  change nothing and show "Leave History to edit this document.". Esc
  closes Measure, then clears the selection, then (if open point 14 holds)
  returns to the present.
- In an Assembly placing Leg four times, change Leg's length from its own
  tab: one grey mark labeled "Leg · Length 650 to 680 mm". Points before
  and after it measure 650 and 680 mm and export with those lengths. A
  nested sub-assembly shows the same way. Changes of Leg before it was
  placed and after its last instance was deleted show no mark.
- Two changes with the same wall time keep their order, a point whose
  build fails shows its step error, and fast dragging while a build runs
  never shows a model from a point other than one of those passed.
- In Table, with Leg at 680 mm on screen, select an older point with Leg
  at 650 mm while that point's model still builds: the tag names the 680
  mm point's date, then "Building" with the 650 mm point's date, Measure
  reads 680 mm under the line naming the 680 mm point's date, Export
  refuses, and `dump` names both points. Once the 650 mm model shows, the
  tag names only its date, Measure reads 650 mm and `dump` names one
  point.
- Edit Bracket, then create an unrelated Shaft in another document.
  Bracket's timeline shows `Present` right of Bracket's newest mark, both
  points show the same Bracket, and `dump` gives them different log
  positions. `Create branch from here` at the newest mark makes a branch without
  Shaft, at `Present` one with Shaft (`branches.md` section 4). Where
  Bracket's newest change is also the project's newest, the two are one
  point.
- On a Phone sized window, Measure and Section open from `Tools`, and
  their sheets leave the timeline's top row in view.
- Mouse, touchpad, touch and keyboard on a Wide window and a Phone sized
  one, checked with debug driver screenshots.

## 11. Changes to other specs

- `design-panel.md`, document title and its menu: `History`, and "Read
  only" on the title box's small line.
- `ux-core.md`: section 3.1, the suggestion bar also hides while History
  is open; section 5, where the timeline sits per size and the collapsed
  timeline above a bottom sheet; section 5.3, the gallery History opens
  from `Tools`; section 5.4, the title menu lists `History`.
- `framing.md`: the timeline counts as covered, and opening and leaving
  History never frame.
- `section-measure.md`: sections made in History are never saved, and
  Measure's line naming the model on screen while another point builds.
- `export.md`: Export of an earlier state, and its file name.
- `named-views.md`: recalling a view in History moves only the temporary
  view.
- `steps.md`, Esc: History's step at the end of the ladder, and a hidden
  draft takes no Esc.
- `projects.md`, Phasing: version history is no longer out of scope.
- `saved-format.md`, "Branches and history: what the format needs now":
  a point is a full log position, and a date only labels it.
- `docs/debug-driver.md`: the messages of section 9.

## Open points

Ordered by how much the first implementation step (plan step 18) waits on
the answer. The first seven block it.

1. (blocks step 18) Side panels in History. Proposal: hidden with the
   title box, the panel button shows them read only, and "Read only"
   shows in the view's tag (pick). Alternative:
   the title box stays in view alone, above the floating panel button,
   carrying "Read only".
2. (blocks step 18) Tools on Phone. Proposal: the suggestion bar hides
   everywhere, and on Phone `Tools` in the place of Undo and Redo
   opens the gallery with Measure, Section, Export and, in an Assembly,
   Interference if open point 8 holds (pick). Alternative: on Phone the
   suggestion bar stays above the timeline, offering only the tools
   History allows.
3. (blocks step 18) Undo and Redo on the timeline. Proposal: marks of
   their own, and undone changes keep theirs (pick). Alternative: only
   changes still in effect, with undone changes and their Undo left out.
4. (blocks step 18) What an Assembly counts as used. Proposal: its inline
   parts are used parts with grey marks labeled with the part's name, and
   a hidden instance still counts, since hiding is the user's view (pick).
   Alternative: inline parts are black, since they live in the Assembly's
   document, and only shown instances count.
5. (blocks step 18) Where History opens. Proposal: at `Present` (pick).
   Alternative: on the change before it, so the first view already
   differs.
6. (blocks step 18) An inline part's tab. Proposal: grey marks for
   changes of the Assembly parameters its numbers read (pick).
   Alternative: only the inline part's own changes.
7. (blocks step 18) Per user state at an earlier point. Proposal: the
   present's sections, shown and hidden steps, parts and instances apply
   as temporary copies, and eyes, `Isolate` and sections work until
   History ends, never saved (pick). Alternative: the ones saved at that
   point, with eyes greyed.
8. Interference in History. Proposal: it works on the shown point, since
   it changes no data (`interference.md`) (pick). Alternative: greyed,
   since 3.3A names only Measure and Section.
9. Material library and named views, once built. Proposal: a library
   change of a material a shown body uses is a grey mark, named view
   changes don't show (pick). Alternative: both show as black marks.
10. A Part made by `Move to own document`. Proposal: its timeline starts
    at the inline part's creation, with the move as a black mark (pick).
    Alternative: it starts at the move.
11. Switching tabs. Proposal: the tab stays in History until `Return to
    latest` or its closing, and comes back to the same point (pick).
    Alternative: leaving the tab returns it to the present.
12. Undo and Redo on Phone in History. Proposal: greyed in place.
    Alternative: hidden, giving the timeline the bottom row. The owner
    decided on 2026-12-23: hidden, with `Tools` in their place.
13. Export file name. Proposal: the document's name with the point's date
    and time, "Bracket 2026-12-16 10-38.step" (pick). Alternative: the
    document's name alone, as in the present.
14. Esc. Proposal: once nothing else takes it, Esc returns to the present
    (pick). Alternative: only `Return to latest` leaves.
15. Phone held sideways. Proposal: the timeline keeps the full width at
    the bottom in one row of description and buttons above the line, no
    dates (pick). Alternative: a side sheet on the left with a vertical
    timeline.
16. Where `History` sits in the title menu. Proposal: after `Export`
    (pick). Alternative: first, above `Rename`.
17. History while a sketch is open. Proposal: greyed with "Finish the
    sketch first", as recalling a named view is (`named-views.md`) (pick).
    Alternative: allowed, the sketch waits like any draft, the history
    group reads `Document` and the camera leaves the sketch's
    orthographic view until History ends.

## Left to the implementation

Taken from the draft as proposals, with no answer needed from the owner
unless he wants one:
- How close marks crowd before they draw as lines, the timeline's height
  on each size and the steps of the date labels.
- Shortening long quiet spans, so two bursts a month apart show side by
  side.
- The selection staying on its point when a new change lands, also on
  `Present`.
- The exact wording of tips and notices beyond those quoted here.

## Revert an assistant batch on desktop

On the open branch of a locally owned project, select an assistant batch
in History and choose **Revert** before the branch controls. This works
after stopping the assistant and reopening the project. Hinagata checks
the original change and rebuilds its inverse across all affected documents.
It keeps independent edits, including a later step rename, and adds a
single compensating change.
The designer's ordinary Undo still applies to their own work.

If another edit touched the same distance, an input no longer matches,
the model fails the check or the project changed during the rebuild,
Hinagata reports a conflict and leaves the design alone. Revert does not
restore an assistant connection.

The red message of a refused Revert stays until the person closes it, goes to
another page, presses Revert again, or changes or undoes something. What an
assistant changes meanwhile leaves it on screen.

Revert also protects picks that a later edit or a pending Redo needs.
For example, it cannot remove an Extrude whose cap sets the end of
another feature, or shrink a flange if Redo would then cut only one of
two holes. It can undo a sketch rename while keeping a new region
selection. Removing a raised seat from a flange can keep independent
changes to the flange and bore diameters.

When Hinagata cannot tell whether an earlier body supplied the material
for a later cut, it can refuse to change that body. A later formula can
also link a pick to a parameter the assistant changed, even when the
formula currently gives the same value.
