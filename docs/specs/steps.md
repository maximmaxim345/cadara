# Step dialogs: Esc, status block, undo and previews

Scope: what every dialog shares, in a Part and an Assembly: how Esc backs
out, how the keyboard reaches its buttons, the status block with its errors, warnings and info lines, why a
fillet, chamfer, revolve or shell fails, the Revolve extent, the Datum
types, undo inside and outside a draft and how a draft previews.
Typing into a dialog's numbers is in `ux-core.md` section 2.4.1, how
fields pick in `picking.md`, the Extrude dialog in `sketch.md` section 7.

## Esc

- The open tool search (`ux-core.md` 5.3.1) takes Esc first, then open
  menus, confirms, renames and the sketch's own dialogs.
- Esc backs out one level per press: it closes an open pick list, then
  cancels a box being dragged, then puts back the number being typed into
  (its value box or dialog field), then cancels a handle drag (a drafted
  value returns to where the drag found it, a draft the drag opened
  closes), then cancels a point or curve drag, then ends a running Line
  chain, then ends the active tool, then Box select chosen for the next
  drag, then clears the selection, then stops showing the free sketch
  geometry, then stops the active pick field, then closes the open dialog.
  In the dialogs inside a sketch an empty field takes no Esc, as it always
  picks, so Esc closes one opened by mistake at once.
- A click on a pick field that is already picking (a step's, the sketch
  pattern's or the sketch Fillet and Chamfer's Corners) stops it once the
  field holds a pick, and keeps it picking while the field is empty.
- A draft with changes (a sketch, a step dialog, the sketch pattern
  dialog, a section or an Assembly draft) never closes on Esc, only Cancel
  discards it, and that Esc shows "Press Cancel to discard the changes" at
  the bottom.
- The Dimension tool armed without a selection stays armed after each
  dimension, like Fusion's: an Esc while one waits for its placement or
  value cancels that one, the next ends the tool.
- Opening Measure or Section ends the Design tree and Parameters
  selection, so Esc reaches them: an Esc drops Measure's picks, the next
  closes it.
- In History a draft of the present is out of sight and takes no Esc, and
  once no dialog, menu or selection (a selected row of the Design tree or
  the Parameters panel too) takes it, Esc returns to the present
  (`history.md`).

- While the keyboard's ring shows (Keyboard below), Esc takes it away
  before all of this. In a dialog that covers the page, like Delete, Esc
  closes the dialog at once.

## Keyboard

- Tab moves a ring through the open dialog in the order it is drawn, Shift+Tab
  back, around the end and the start (`icara::focus::step`). It visits
  everything that takes a press or a value: buttons, choices, check boxes,
  number fields, the pick fields with their Clear, and the footer.
  A greyed one is passed over. What the ring reaches scrolls into view.
- Accept comes before Cancel, also while it is greyed, so Tab after the last
  number never leads to the button that discards the step. Export and Insert
  come before Cancel in the same way. A Delete question starts on Cancel.
- Tab starts after the number that takes typing (`ux-core.md` 2.4.1), or
  after the field with the caret. Without a number it starts at the top.
- Space presses the control with the ring, which stays there, so another
  Space presses again.
- Enter depends on the dialog:
  - With an Accept (steps, joints, the tools inside a sketch), Enter accepts
    wherever the ring is, so a number, Tab, Enter does what it does without a
    ring. Only on Cancel it cancels. On a number it keeps what was typed, else
    accepts. While Accept is greyed Enter does nothing.
  - The Sketch and Section dialogs have an Accept or Finish that Enter doesn't
    press without a ring (`ux-core.md` 2.4.1). There Enter only presses with
    the ring on one of the two buttons of the footer. In a small window the
    popover of the sketch's chip has no Finish, so there Enter presses the
    control with the ring like Space.
  - Without an Accept (a Delete question, Export, Measure, Interference, the
    Insert picker), Enter presses the control with the ring like Space.
- With the ring, a held Space or Enter acts once, also when its press closed
  the dialog.
- A row of choices that touch, like Add, Subtract and New body, is one stop.
  Tab enters it at the chosen one, Left, Right, Home and End move the ring
  along it, and only Space chooses, since each choice is an undo step and a
  rebuild.
- A list of rows, like the pairs of Interference or the documents of the Insert
  picker, is one stop too, also with a heading between its rows. Tab enters it
  at the selected row and Up, Down, Home and End move along.
- On a number, Space opens the field with its text selected, and a digit, `.`,
  `-`, a letter, `(` or `=` replaces the number right away. Backspace and Delete do nothing
  there, so they never delete what is selected in the view. A text field gets
  the caret from Tab.
- A digit or a letter typed while the ring is on something else goes to the next number
  after it, so `10`, Tab, `5`, Enter, Enter sets two numbers and accepts, also
  with a button between them. On the unchecked box of a joint's limit it
  checks the limit and goes to its number. The field opens with the digit
  itself, so a Space or Enter typed right after it is part of the typing.
- Without a ring everything works as before: Space opens the tool search,
  Enter accepts, and letters go to the number with the blue outline
  (`ux-core.md` 2.4.1) or start their tool in a dialog without one.
- Only the keyboard shows a ring. A click, a tap or a drag anywhere takes it
  away, and so do typing into a field and closing the dialog. The next Tab
  starts anew, also in the same dialog opened again.
- The ring belongs to the control's name. When its control goes away or turns
  into another, the ring goes too, and the next Tab goes on from its place. It
  never moves onto a neighbor by itself.
- Tab stays in the open dialog. Where a dialog covers the page (a Delete
  question), it stays in that one. While a menu, the pick list or a question
  is open, neither Enter nor a digit reaches the dialog under it, and Tab
  closes a menu first (Menus below). F6 leaves a dialog for the page beside it
  (`ux-core.md` 6.5).
- While a shape is being drawn in a sketch, Tab, Shift+Tab and digits belong
  to its sizes (`sketch.md`), not to the dialog.
- The ring is 2 px in `icara::theme::FOCUS`, a dark blue at least 3 to 1
  against every background it lies on, with a 1 px white line inside for
  buttons filled in ink or blue. The number that takes typing keeps its thin
  light blue outline, so both can show.

### Menus

- An open menu takes the arrow keys, Home, End, Tab and Esc before the page and
  before an open dialog, and with a ring Space and Enter too (`icara::menu`).
  Left and Right do nothing where no submenu opens or closes, so History stays
  where it is. Other keys go on to the page, like F2, H and Delete, which act on the
  selected row. This holds for every menu: the row menus of the panels, the
  title menu, the pick list, the view cube's menu and those of the Projects
  page.
- Opened with the keyboard, a menu starts with the ring on its first entry and
  ignores the pointer under it until that moves or presses. Opened by a click
  or a finger it shows none, and the first Down or Home puts it on the first
  entry, the first Up or End on the last.
- Up and Down move the ring from entry to entry and around the ends, Home and
  End to the first and last. Separators and greyed entries are passed over, and
  a long menu scrolls. Space and Enter choose the entry.
- Right, Space or Enter on an entry with a submenu opens it with the ring on
  its first entry, Left closes it and the ring is back on the entry.
- Esc closes the menu and changes nothing else. Tab closes it too and goes on
  in the page.
- When a menu opened with the ring closes, the ring returns to the button that
  opened it, if that button is still there. A dialog that covers the page, like
  Delete, does the same.
- The entry with the ring does what hovering it does: in the pick list the view
  shows what it picks (`picking.md`).

## The status block

- The title of a step dialog is the name of its row in the Design tree, like
  "Extrude 3", so it says which one of several is open and follows a rename.
- Every dialog, the sketch and sketch pattern dialogs included, shows the
  step's errors, warnings, draft notice and info lines in one status block,
  above its inputs except in a step dialog and the Insert, Move and Joint
  dialogs.
- A line of the block is an error (a red `!` in a circle, text in `INK`), a
  warning (an amber triangle, text in the same dark amber `WARNING_INK`,
  which also draws the triangles of Design rows and of a Phone dialog
  chip) or an info line (an "i" in a circle, icon and text in
  the grey `DIMMED_INK`, `ux-core.md` 6.7). An info line says what the
  step did that needs nothing done ("Doesn't touch the body, so this
  becomes a separate part."), after the errors, warnings and number hints.
  Errors and warnings also mark the step's Design row, info lines mark
  nothing outside the dialog.
- These show it above the footer (`icara::Dialog::hint`), in a sheet too,
  with the hint of a number whose text they don't take ("Depth: Enter a
  length other than 0, like 10 or 5 mm.", the field outlined in `DANGER`),
  why the part parameter overrides of an Assembly instance fail its part
  ("Leg builds nothing with these values.", `assembly.md`) and a Joint
  number a limit holds ("Angle: Held at the maximum, 110°."),
  followed by what the step still needs before Accept ("Pick the face or
  plane to extrude up to.") or, while a Joint snap field picks, its
  prompt, so a line that appears after a press or a key in the dialog
  moves none of its rows. A floating step dialog keeps the place of a line
  that leaves until it closes or shows another step, and a floating
  Insert, Move, Parameters or Joint dialog until it closes or shows
  another instance or joint, so Looks right, a pick or a corrected number
  never moves its footer up under the pointer, and a Hole keeps its hint
  line while it has no hint.
- A number's error goes with its field: where another Extent puts something
  else in the place of Depth, as To face does, the error of Depth goes too, and
  Depth shows the step's last good number when it comes back.
- A number only begun, an empty field, a sign or a point, is no error while
  the caret is in its field in a step dialog or in the Insert, Move, Joint or
  Pattern dialog of an Assembly: no line comes up and `Accept` stays where it
  is, greyed. Leaving the field like that shows the line.
- A pick field of a step dialog never gets shorter while the dialog shows
  the step, so the rows below it stay when a short name replaces one that
  took two lines (`icara::held_height_top`). A pick still moves
  the rows below it down by what it adds: the second line of a long name or
  the "From edge 1" of the first edge picked for a Hole.
- A Move of a part with several bodies opens with an empty Body field, and
  Accept waits with "Pick a face of the body to move." until one is
  picked. A Move saved without a body still builds and moves nothing.
  Its Type `Align` places the body by two picks instead of numbers
  (`align.md`).
- A Shell opens with an empty Leave open field unless faces were
  selected, and Accept waits with "Pick the faces to leave open." until one is
  picked. A Shell saved without a face still builds and hollows nothing.
- The sketch dialog (in a Phone chip's popover too), the sketch pattern,
  sketch Fillet and Chamfer, Polygon, Text and Move dialogs show the hints of
  their numbers above the footer too, under what to pick or do next
  (a bottom sheet grows by that line), and its freedom line holds
  its place once it has a plane. The floating sketch dialog keeps the
  prompt's line while no prompt shows and holds the place of a hint that
  leaves like a step dialog, so arming Dimension or another tool moves
  neither Cancel nor Finish.
- The chips of a dialog's selection fields start on one line whatever
  their labels, and each keeps to one line of text, cut where it doesn't
  fit.
- A number reading an expression shows its value ("= 12 mm") left of its
  box where its label and the value fit beside it, else under the box on a
  line the field keeps while empty. A box whose text doesn't fit, such as
  `height - wall - 3`, takes the free width of its row at once, up to twice its
  own, so it grows only one time while somebody types and the rows below stay.
- Text a number field of a step dialog, of the sketch pattern, sketch
  Fillet and Chamfer, Polygon or Text dialog or of an Assembly's Insert, Move or
  Joint dialog refuses (a value past its limits, or a parameter not made yet)
  applies once another number entered in the dialog (Enter, Tab, leaving
  its field or leaving the tab) or a change in the Parameters panel gives
  it a value the field takes, with the dialog still open: the
  preview follows, Accept keeps the expression, and a change that makes no
  refused text valid applies nothing.
- An Extrude or Hole with All keeps a greyed Depth row reading "Through
  all" (a Hole its Bottom rows under More options too), an Extrude with To next
  one reading "To next", a Hole with To face its End face field in the Depth
  row and its Bottom rows greyed, so pressing an Extent button moves
  neither it nor the rows below. Leaving To face picks into the field the
  dialog opens with.
- The tip of a greyed dialog number opens right of its row, so it covers
  neither the row nor the rows below. Where the window has no room there, as
  in a bottom sheet, it opens above the row, or below it at the top of the
  window (`icara::side_tooltip`).
- An error that names a pick input offers Pick again, which activates that
  field, and so does the warning of a Fillet or Chamfer counting the picked
  smooth edges (`Shape::is_smooth_edge`), which stay as they are while the
  sharp ones build.
- Looks right accepts a pick repaired from its neighbors, its position or
  its profile, or the piece used of a cut edge or face, and that warning stays while a pick field turns the preview
  off. Each Looks right keeps the picks of its own warning, and further
  picks into the field leave them as confirmed. A new pick is only repaired
  to something near it that faces alike, else it is lost (`naming.md`
  section 10). On an Extrude that turned to the other side of its profile it stores that side
  (`sketch.md` section 7).
- A step that picked one piece of a cut body keeps to it when a line of the
  body or of the cut is drawn again, and warns when it had to find it under
  another id or can't tell it from the others (`naming.md` section 16).
  Looks right or picking the body again ends the warning.
- Hovering an error that names a picked edge ("Edge 2") draws that edge
  hovered, also over the field's picks (`Inbox::named`),
  until the pointer leaves the line, the line goes, the dialog closes, an
  undo or redo or the tab is left.
- The draft still builds while a pick field turns the preview off, so a
  step that fails says so too.
- A step never builds from a pick that may have changed, or from a failed
  input, without saying so: a wrong shape with no warning is the worst
  outcome, a warning with Pick again or an error is fine.
- A warning leaves its Part, to the exports, Drawings and Assemblies of the
  part, when the shape may differ from what was asked for: a lost or repaired
  pick, a hole or cut that removes nothing, bodies that were not joined, a result
  that isn't a sound solid. It stays in the Part (`StepWarning::only_here`) when
  the shape is what the step asks for all the same: it adds only material that is
  there already, moves faces by 0 mm, picks edges that are smooth already, copies a hole past
  the edge of the body, or is a Pattern that also copies steps between the picked
  ones. The same goes for surfaces an imported
  file has beside its solids, and for the damaged parts of such a file, which get a
  line of their own (`export.md`). A warning of a sketch, datum or image counts only
  when a later step takes its shape from it.
- A picked region found again by its point or its curves
  (`Profile::covered_by`) warns with Pick again and Looks right, which
  keeps the pick and its names and stores the regions it covers now, so
  the warning returns only when they change. One region with the stored
  outline, only cut at more points or keyed by another curve crossing
  where a piece starts (a line touching it) or by one lying on it (a line
  drawn on a projected edge), or bounded by every piece of
  a circle it held whole (a touching line deleted, a chord drawn inside a
  hole), builds without the warning (`docs/specs/naming.md` section 12).
- A picked region is found again while at least half of its outline is still in
  the sketch around it, also where it was moved to, with a corner rounded or a
  part trimmed off, and with all pieces that new curves cut it into, such as a
  rectangle cut in four or a circle cut in two. It then builds with the
  warning, without what lies around it. Copies that a sketch pattern no longer
  makes after its count dropped don't count against a pick around them, such as
  a plate around slots or with notches in its edge. When the outline of the pick was
  all the sketch had, and all of it is deleted and another one drawn around the
  picked point, such as a hexagon for a circle, the step takes that one with the
  warning, and sketches and picks on its caps stay. Picks of its sides and their
  edges are lost, as those are new. Two outlines, one drawn elsewhere or one left
  open are not taken. Otherwise it is lost and
  fails its step with Pick again, as when two circles no longer overlap where
  their overlap was picked, or when what is left fits the region around it as
  well. The lost pick stays counted in the field, also when the sketch changes
  under the open dialog, until a region picked anew takes its place, one for
  each lost pick. A pick saved before this rule builds the region at its point
  with the warning, until it is picked again. Editing its step or adding a pick
  to it keeps it as it is.
- The sketch dialog folds its lost projections into one error whose Delete
  removes them and their constraints as one draft step, and those of a
  suppressed step into one line naming it, without Delete.
- A step reading a sketch with errors (its profile, path, sections or a
  line it turns about or moves along, `ModelingOperation::read_sketches`)
  warns, naming the sketch ("Sketch 3 has errors, so Extrude 4 may be
  wrong."), and one whose sketch failed names it in its error ("Sketch 3
  failed, so Extrude 4 can't build.").
- A Fillet, Chamfer, Flange or Convert to sheet that lost some of its edges builds the rest and warns
  how many it lost, with Pick again, and fails only with none left. Edges
  on a suppressed step count as lost, and the warning names the step: "1 of
  3 picked edges is on Extrude 2, which is suppressed.", or "2 of 3 picked
  edges were lost, 1 of them on Extrude 2, which is suppressed."
- A Fillet or Chamfer rounds every piece of a picked edge an earlier step cut,
  and warns with Pick again, and Looks right where it can keep what it took,
  when it leaves some out (`naming.md` section 21).
- A field holding a list of picks (edges, faces, bodies, features, path
  curves, loft sections) keeps a pick the model lost (`BuiltModel::lost_picks`)
  until a new one takes its place: each pick added takes the place of one
  lost pick, also in the order of the list, and further ones are added
  behind. The warning or error ends once nothing is lost
  (`crates/part-workspace/src/lost_picks.rs`).
  - A pick on a suppressed step keeps its place, since unsuppressing the
    step brings it back, and a new pick is added beside it.
  - With chain selection on, a click replaces the whole chain, and the next
    pick into the Centers or References of a Hole drops all its lost ones.
  - The line about lost picks offers Pick again also while its field picks,
    and pressing it says what to click: "Click an edge in the view to use
    it instead."
  - Beside it stands Remove while the field holds other picks too. It drops
    every lost pick of the field, those on a suppressed step included, as
    one undo step.
  - A lost region offers only Remove, since a new one is added beside it.
    With no other region left its field takes new picks as usual.
  - Undo brings a replaced or removed pick back with its warning, inside
    the dialog and after Accept.
  - A change of the model under the open dialog, such as a new parameter
    value, drops no pick from a list: one it takes away stays as lost, one
    it brings back shows as picked again, and one repaired from its position
    stays. A feature or body whose picked face is gone stays picked by the
    faces it has now, and a chain keeps the curves it had. Only the Curve of
    a Rib or a Contour flange drops a curve that is gone.
- A sketch whose closed profile (curves joined end to end without a branch)
  crosses or touches itself warns "The profile crosses itself, check its
  dimensions." (`profile::chain_crosses_itself`).

## A step someone else changes under its dialog

Another tab, another window or another person can change a step, a joint, a
placed part or a parameter while its dialog or row is open. The dialog stays
open with its values, and Accept writes only what was changed in it.

- A step that got another name keeps it, and the dialog, the Design row and
  the undo steps of the draft take that name at once. Only a name the dialog
  itself gave (a fillet dragged into a chamfer) is written. An Assembly's
  dialogs show the old name of a joint or part until they close, and Accept
  keeps the new one.
- A step that was deleted leaves its dialog open and previewing, with the
  warning "The step this dialog edited was deleted since. Accept adds it again
  as a new step." (Finish in a sketch). Accept puts it back with its name and
  its id, so steps that read it work again. It goes before the next step of
  those that followed it, or at the end when none is left, and in any case
  after the nearest step left of those before it. The rollback bar stays where
  it is. Cancel leaves the step deleted.
- Accept adds the deleted step as it was right before its deletion and then
  makes the edits of the dialog to it, as one entry. So what others changed
  before they deleted it stays, also when the change and the deletion arrive
  together, as after working offline. The step is read from the project's
  history once, when the dialog finds it gone. The edits stay when the
  deletion turns out undone, or when two people both accept their dialog of
  the step. One case is lost: a number typed as an expression goes back to
  that text when the other person, unseen, typed something else for it after
  undoing the deletion or in their own Accept.
- A joint or placed part that was deleted does the same with "What this
  dialog edited was deleted since. Accept adds it again as a new one." It goes
  to the end of its list. The joints that went with a placed part stay gone.
  A joint whose part is gone too can't be accepted, nor can a placement whose
  inline part was deleted with it.
- When the deleted item comes back before Accept (its deletion is undone),
  the warning goes, and Accept changes that item. This also holds for a dialog
  that was cancelled and opened again with Undo. Only a dialog opened from the
  recovery file adds the step as a new one at the end.
- The row of a parameter being typed takes the name and value the parameter
  got elsewhere, except where something was typed, so a typed value goes to
  the renamed parameter. A field typed back to what it was counts as not
  typed. When the parameter was deleted, a row with something typed becomes a
  new row at the end, with the notice "width was deleted since. Enter adds it
  again.", and any other row closes.
- An open dialog reads a parameter renamed elsewhere by its new name, and
  takes the value of one deleted elsewhere, like when it is renamed or deleted
  in the same window.
  This also holds for a dialog left open in a tab that was closed meanwhile,
  once its document opens again, while the project stayed open.
- Values of a step that change elsewhere show in its open dialog only after
  it closes. Accept keeps them unless the dialog changed the same input.

## Help on an option

An option whose label can't say what it does has a card: its name, a small
drawing where words are not enough, and at most two short sentences. The
step dialogs, the Polygon, Flat pattern, Material, Joint and Export dialogs
and the views of a drawing have them. An option like Depth, Count or Flip has
none, since a card would only repeat its label. Where the card of a row lists
its choices, it has words for every one of them, also for a plain one like
Distance or Add.

A small grey `?` stands after the label of each row that has a card, so one
sees without trying where help is. It lies in the free room of the row and
moves nothing.

- Mouse: a click on the `?` opens the card at once, and it stays wherever the
  mouse goes. The next click closes it: on the same `?` or on the card it does
  only that, elsewhere it also does what it does without a card. A key closes
  it too.
- Mouse at rest: the card also opens once the pointer rested on the label, on
  its `?`, on one choice or on a checkbox for 0.8 s, and closes when the
  pointer leaves. On a label it lists every choice. An open card goes on to
  the next option at once. A press closes it until the pointer rests on
  something else, and opens none for an option it put under the resting
  pointer. The box of a number and a pick field open none, only their labels,
  so nothing covers the view while the user types or picks.
- Finger: under touch density the whole label takes the tap with its `?`, and
  the choices above and below it keep their 44 px. A tap on it opens the card
  and the next tap anywhere closes it. A long press on a choice opens the card
  of that choice.
- Keyboard: resting the ring on an option for 0.8 s opens its card, a key
  closes it. Tab doesn't stop at a `?`. A screen reader is told the words after
  the name of the control.
- The card opens right of the dialog, or above what it explains where the
  window has no room there, as on a phone. A tap on it only closes it.
- A greyed option says at once why it is greyed, like "Pick an axis first" on
  Flip, on hover and on a tap, and so does the label of a row that is greyed
  as a whole: Flip without an axis or a plane, Bottom, Fit and
  Threaded of a Hole, "Add another radius", `Export DXF` of a Flat pattern and
  `Edit` of a Material. A greyed number says it in its field.

The words stand in the `option_help.rs` of the Part and the Assembly
workspace, and one line, `icara::option_help(rows, HELP)`, gives them to the
rows of a dialog, found by their labels. `crates/cadara/tests/option_help.rs`
opens the step dialogs and the Joint dialog and fails for an option that has
neither a card nor a place on its list of plain labels.

## More options

The Hole, Sweep and Coil dialogs show the rows everybody needs first and fold
the others under one line, the last one above the footer. Closed, it names
what is inside, like "More options: edges, bottom".

| Dialog | Under More options |
|---|---|
| Hole | From edges with its numbers, Bottom, Tip angle |
| Sweep of a sketched profile | Type with Guide rail and Profile scaling, Orientation, Taper angle, Twist angle, Chain selection |
| Coil | Size by, Height, Direction with Flip |

- Only a press opens it, and since its rows are the last ones, nothing but the
  footer moves. Where they don't fit, as on a phone, the inputs scroll until the
  rows show, at most until the line is at the top. It then stays open for every step of that kind until the app
  closes, and another press closes it.
- An option that differs from what a new step starts with is never hidden: a
  step edited with one opens with the rows in sight, and a pick or a drag in
  the view that changes one opens them. An expression and a text the number
  doesn't take count as changed too. An error or a warning that names one of
  them also opens them. The line is then greyed and says "Stays open while
  one of these is changed or needs a look". Changed back or fixed, the rows
  stay until the dialog closes, so none leaves on its own.
- Flip on a Hole is always beside Depth or End face, so an error that asks
  for Flip leaves More options alone.
- Closing the line ends picking into From edges.
- Digits and Tab go only to the numbers in sight.
- In the Joint dialog the same line folds the limits (`assembly.md` section 9).

## Why a step fails

- A fillet or chamfer on at most four chains of edges that does not build
  names why (`walk/edge_feature.rs`): a corner it can't end at, when
  picking the sharp edges meeting there builds, else a size that built in
  up to three tries below the one asked for, rounded down to two digits.
- It blames the face beside an edge only when the room that face leaves
  lies within 1.5 times of that size and, with several chains, that edge
  alone fails too, and names a face under 0.1 mm wide by its width. When
  that edge builds alone and the room is half the way to another picked
  edge across the face, it names both edges as meeting there. Else the
  text says what to try. When smaller sizes were tried and failed too and an
  edge ends in a corner more than 0.01 mm off its faces (`combine.md`), it
  names that edge and says to leave it out
- The size in such a text reads in the unit of the document that shows it,
  rounded down to two digits there as well ("Try a radius of 0.031 in or
  less." for 0.8 mm), so typing it builds. The build keeps the size in
  millimeters whatever the unit is, so the text follows a switch of the
  unit. An Assembly shows millimeters.
- A fillet or chamfer on an edge that another edge of the same face touches
  in one point, like the rim of a plate and a round boss that just reaches
  it, is refused before the kernel gets it, which built none of those tried
  and can crash (`touched_edge`). The error names the picked edge, or the chain
  running on from it, and says to leave a gap or an overlap larger than the
  size, which builds. Only a point where three faces meet counts. Where more
  meet, as at a boss that touches with a corner or touches two sides, an
  edge like this can build, so the kernel still tries it and can crash.
- A fillet or chamfer that leaves a face of the body that cannot be drawn
  counts as one that does not build.
- A fillet or chamfer whose new faces (not the faces it trims) meet a
  face of their solid they share no corner with, as one larger than a
  thin wall behind its edge does, builds and warns "The chamfer cuts through a face behind its
  edges, so the body crosses itself. Try a smaller distance." (a fillet
  says radius). A handle drag checks it on release.
- Where fillets meet in a corner, rounding decides whether the kernel
  closes it. When such a fillet comes out broken, the release builds it
  again with its radius changed by at most 0.0000001 mm, up and down, up to
  five times, and takes the first sound one (`with_nudged_radii` in
  `walk/edge_feature.rs`). A fillet that crosses another face is not tried
  again, and a chamfer neither.
- A fillet or chamfer that makes a solid the kernel's checks refuse out of
  one they pass also builds, and warns on release "The fillet left faces
  that don't fit together, so later steps and exports can go wrong. Try a
  smaller radius, or fewer edges at once." (a chamfer says distance). The
  warning above goes first, so a step shows one of the two.
- In a fillet with several radii the message names the set, like "In set 2,
  the fillet is larger than the face beside Edge 1 allows. Try a radius of
  18 mm or less.", with Pick again on the Edges of that set. The size it
  gives builds beside the other sets as they are, or without them when
  another set fails too. Where fillets of two sets meet across a face it
  names both edges and both sets.
- A chain of tangent edges takes one radius, since the kernel would let it
  run from one to the other depending on the order of the picks. An edge on
  a chain an earlier set rounds takes the radius of that set and warns, with
  Pick again. A radius that changes on purpose (`edge-pick-preview.md`) goes
  over the whole chain.
- A fillet whose radius changes has to pass the kernel's checks, not only
  draw, since the kernel now and then gives one that crosses itself. "Try a
  radius of 4 mm or less" then holds for both ends. At a corner it can't
  end at it says "Use Add another radius to round the edges that meet it
  there too. A radius of 3 mm builds.", once that built.
- The end with the start radius is found by the way a face beside the edge
  runs along it, with the corner there as a second witness: by its name when
  that holds no number given by position, else by its direction from the
  edge, which tells until the part has turned by about 50 degrees. When the
  two disagree or only one of them tells, except the name of the corner, the
  step builds and warns "The start and end radius may hold at the wrong ends
  after an earlier step changed, check them." with Pick again and Looks
  right. When nothing tells the ends apart it fails with Pick again on
  Edges. One case trades the ends without a warning: a corner told only by
  its direction, when the extrude is turned over and the edge turned by more
  than about 127 degrees since the fillet was made. Then both witnesses name
  the same wrong end.
- Looks right on an edge repaired from its neighbors or its position stores
  the corner of the start along with it, so the direction still tells.
- In a chamfer of two distances the message names the one to lower, like
  "Try 9 mm or less for Distance 2.", which builds with the other left as it
  is. It says "for both distances" when lowering neither alone to that size
  builds. In a chamfer of a distance and an angle the size is the most the
  distance may be at that angle. An angle at which the cut never reaches the
  other face names the angle to stay under ("Try an angle below 90 deg.").
- A chain of tangent edges the kernel refuses from the picked edge builds
  once more from another of its edges.
- A fillet with several radii the kernel refuses builds once more with the
  smallest radius first, which it may take. The order of the sets in the
  dialog stays.
- A handle drag skips these retries and the diagnosis until its release, and
  the diagnosis starts no trial build 1 s after the failure
  (`DIAGNOSIS_TIME`).
- A fillet, chamfer or shell that fails leaves the part as it was before
  the step, though the kernel wrote into it while it tried, so a size its
  text names builds the same right after the failure, in a later step and
  when the project is opened again.
- A revolve whose profile crosses its axis is refused.
- A profile reaching at most 1e-6 mm past its axis, as a point drawn onto
  the axis with snapping off does, builds as if it ended on the axis, with
  no bore.
- An Extrude, Revolve, Sweep, Loft, Contour flange, Thicken, Hole, Pattern or
  Combine checks the body its boolean gives (a Coil, Gear and Rib check more,
  `docs/specs/coil.md`). An add
  leaves no less than the larger of body and tool and no more than both
  together, a cut takes away no more than its tools hold, within 0.1 % (not
  checked for a Combine or for bodies that overlap each other). Every new
  face draws whole: its triangles cover its area within 10 % and a strip
  0.01 mm wide along its boundary. A large face counts as whole when coarse
  triangles cover it that well, and is meshed at 0.01 mm when they don't.
- A body whose merged faces fail this keeps them unmerged. One that fails it
  unmerged too is made once more with gaps and overlaps up to 0.0001 mm taken
  as touching. Such a second body can lose a tool, so its volume also has to
  agree with what a boolean of its own finds the tools share with the body,
  within 0.5 % of the tools (not checked where the 0.1 % above isn't). When
  that fails too, a first body whose new faces don't draw whole still counts
  if the kernel's checks pass and its volume agrees in the same way.
  Otherwise the step fails with its message for a failed boolean and the body
  before it stays, without a preview of what the step would have added.
- A body that didn't draw whole before the step, or a tool that doesn't, is
  not held to this, so the steps after it still build.
- "This cut would remove the whole body." only shows when the tools hold at
  least the volume of the body, which counts what bodies share only once.
- A shell hollows only the solid holding the opened faces and fails when
  the result has no volume, inward is not smaller, or the kernel's checks
  find it invalid. Those checks run last since they can crash on a solid
  without volume.
- It also fails when its triangles would leave a gap in an exported file, or
  when a picked face stays closed: because it runs smoothly into a curved
  face, or because the walls fill the part behind it. The kernel's checks pass
  both. Like any other failed try, such a result first gives way to the next
  way of building the walls below, and only when none is right the step shows
  its message. A Shell saved before this check that built such a body now shows
  as a failed step or gets its right walls.
- A shell whose open face an earlier step split opens the piece that fits
  the pick best, as before, and says which piece it left closed. When none
  fits best, which failed before, it opens all of them. Both warn with Pick
  again and Looks right (`naming.md` section 13).
- It also fails when a corner of the inner wall of a curved face lies
  nearer to that face than 99 % of the thickness, as on the wall of a
  round face offset past its axis: walls of 22 mm in a cylinder of radius
  20 mm would leave a bore of radius 2 mm. A wall without corners, as of a
  whole sphere, is measured as a whole. The wall of a real shell lies at
  least the thickness away from its face, and a flat face's wall exactly
  so, so no real shell fails this. It gives the message of a shell whose
  thinner walls build: "The walls are too thick for this body. Try a
  smaller thickness."
- A Shell saved before this check that built such a bore now shows as a
  failed step with that message and the body before it. Nothing in the
  project changes.
- Inward walls as thick as the radius of a rounded edge or thicker swallow
  the rounding, and the hollow gets a sharp edge there. The same goes for a
  chamfer. The kernel builds that only with every face intersected, which is
  tried when its default fails. Such a result may leave out the inner wall of
  a face when the hollow comes no nearer to that face than the thickness and
  no farther than three times the thickness.
- Other inward walls the kernel's default refuses, as of sides that are one
  arc and one line, build that way too when every kept face got its inner wall.
- A cone builds only with sharp joins, which are tried last and under the same
  condition. A body with a spline side skips them: there they never built what
  the others could not and could run for minutes. A Thickness handle drag leaves
  them out until its release, so a cone shows the shell's error while the handle
  is held. Dragging a handle of a later step still gives the cone its sharp
  joins, even when the Shell has to rebuild during the drag.
- "This body can't be hollowed from the opened faces, not with a thinner wall
  either. Open other faces." says that a tenth of the thickness failed as well,
  as on a loft from a rectangle to a circle opened at the circle, where its
  corners run out. Opened at the rectangle it builds.
- A body with a thread on it that doesn't hollow says "The shell can't hollow
  this threaded body. Put the Thread after the Shell." It says so after the
  tries at the set thickness and tries no thinner wall, since each try takes
  seconds on a thread. Many threaded bodies do hollow, as an M24 rod with walls
  of 3 mm.
- Whether the kernel finds the walls can depend on the order in which it takes
  them, as on a threaded body. So when all else failed, a Shell tries the
  default in the reverse order and then every face intersected in two more
  orders. These are the same every time and on every machine, and the first
  sound hollow is taken. A Thickness handle drag leaves them out until its
  release too.
- Known limits: a face that meets a wall in an inward corner doesn't open, as
  the floor of a cup that is hollowed again. A thickness of exactly the radius
  of a rounded edge fails as too thick, a little more or less builds. On a loft
  with rounded edges the kernel can run for many minutes at single thicknesses
  above the radius, such as 7 mm with a radius of 5 mm, until Stop or Cancel
  ends the build. A slightly different thickness builds.

## Adds that touch the body only along a line

- The flat end of a handle that lies against a round neck touches it only
  along a line, as do two round posts side by side. Such an Extrude,
  Revolve, Sweep, Loft, Contour flange, Thicken or Pattern isn't joined along
  that line.
- When the kernel's own result there is wrong, as it is for most handles
  that reach past the rim of the neck, the added solid is moved about
  0.000001 mm off the line and joined where else it reaches the body. The
  step warns "This touches the body only along a line, so it isn't joined
  there. Move it into the body." What reaches the body nowhere else stays
  a part of its own.
- The move never opens or shifts a face lying flat on a face of the body.
  Where it would, or where the moved solid gives a wrong result as well,
  the step fails with "This can't be joined where it touches the body only
  along a line. Move it into the body or away from it." and the model
  stays as it was before the step. A Pattern fails with its usual message
  for a copy that can't be combined.
- A result counts as wrong when the kernel finds it invalid, its volume
  isn't that of the body and the added solid together, or it crosses
  itself near the added solid and the body didn't before. When that volume
  can't be computed, a valid result stays. While a handle of the step is
  dragged, this check waits for the release, and the step says nothing
  about what it adds.
- A saved step whose result was right builds as before. One whose result
  was wrong builds the new one or fails.
- An Add that reaches two bodies touching each other, and a Coil, Gear or Rib,
  have their own checks and don't move. A Combine that joins bodies moves its
  tools the same way (`combine.md`).

## Bodies that overlap or touch each other

- Extrude, Revolve, Sweep, Loft, Coil, Gear, Rib, Contour flange, Thicken, Hole
  and Pattern take bodies that overlap each other like bodies that touch: an Add fuses every body it
  touches into one, and a cut cuts each body it reaches.
- An Add over bodies that touch each other fuses every body as its own
  shape, which leaves no wall between them inside the solid. A step saved
  before version 60 of the Part data (`saved-format.md`) fuses them as one
  shape and can keep that wall, as two faces lying on each other, with a
  line across the faces outside where the bodies meet. The wall shows in
  Section. It stays when the step is edited and goes when the step is made
  again.
  A New body that keeps its faces (`naming.md`) stays a body of its own
  where the tool meets it only along a line.
- Either way the solids it made are checked: the kernel has to find them
  valid if it found every body valid before, and their volume has to be
  that of the bodies and the tool together. When a way fails, the other one
  is taken. When both fail, the bodies fused as one shape stay, with the
  warning "The result isn't a sound solid, so later steps and exports may
  fail." While a handle of the Add is dragged, the bodies are fused as one
  shape and the check waits for the release. A Coil, Gear or Rib has its own
  check and fails in place of that (`coil.md`).
- A cut over bodies that touch each other checks what it left the same way,
  against the volume of the bodies without the tool. When that fails, or a
  small cut through large bodies misses one, every body is cut on its own, and
  when that fails too, the first result stays with the same warning. A cutting
  Coil only has its own check, and fails when that refuses the bodies cut as
  one shape. A cut that leaves nothing of the model fails, also when the
  bodies touch.
- A Pattern of a feature that added to or cut touching bodies copies what
  the feature changed, without the wall between the bodies. What it added
  and removed has to explain how the volume of the bodies changed.
- A copied cut that runs through touching bodies cuts every body it reaches.

## Revolve extent

- The Revolve dialog reads Profiles, Axis with its origin axes and Flip,
  Extent, Angle, Second angle and Operation.
- Extent is One side, Symmetric or Two sides, like Fusion's: One side
  turns the profile the whole Angle one way, Symmetric half the Angle each
  way from the sketch plane, Two sides the Angle one way and the Second
  angle the other way. The axis's Flip turns both the other way.
- Second angle takes a value only with Two sides. With One side and
  Symmetric its row stays in place, greyed, reading "One side" or "Half
  each way", so pressing an Extent button moves no row, like Extrude's All.
- Angle takes 360° at most, and a negative Angle turns the other way.
  With Two sides Angle and Second angle turn the same way (both negative
  or both positive, a Second angle of 0 goes with either) and add up to
  360° at most. A value past that is refused with its hint, like an Angle
  past 360° ("Angle: Enter angles adding up to 360 at most, like 90 and 90
  deg.", "Second angle: Enter angles turning the same way, like 90 and 30
  deg."), and a handle drag stops exactly there, knob and value box
  included.
- Expressions are checked as a pair once both have their values, so
  Angle `350 deg - p` with Second angle `p` builds for every `p` from 10°
  to 340°. A pair a parameter pushes past the limits fails the step with
  that hint, naming the later of the two inputs that reads an expression.
- Symmetric keeps the Angle, so the revolve keeps its size. Two sides
  keeps the Angle and sets the Second angle to the Angle, or to what the
  Angle leaves of a full turn when that is less.
- A full turn builds the same ring with every extent.
- The drag handle is a knob at the end of an arc from the profile. With
  Symmetric the arc runs half the Angle each way, and dragging its knob
  turns both ends. With Two sides the Second angle's knob turns the other
  way while that number takes typing (Tab moves typing to it).
- A Revolve saved before the extent existed reads as One side.

## Datum planes, axes and points

- A Datum is a work plane for sketches, mirrors, images and sections, a
  work axis for the Axis fields of other steps or a work point for the
  point fields of a Datum. Its dialog reads Type (Plane, Axis or Point),
  Method, then the rows of that method. A new Datum is a Plane.
- The methods of a Plane:
  - Offset: Base plane with its origin plane buttons, Offset.
  - Angle: Base plane with its origin plane buttons, Axis with its origin
    axes and Flip, Angle.
  - Midway: First plane and Second plane, each with its origin plane
    buttons.
  - 3 points: Points and Flip.
  - Edge + point: Line with its origin axes and Flip, Point.
  - Tangent: Cylinder, Base plane with its origin plane buttons, Angle and
    Flip.
- The methods of an Axis:
  - Edge or face: Line with its origin axes and Flip.
  - 2 points: Points and Flip.
  - 2 planes: First plane and Second plane, each with its origin plane
    buttons, and Flip.
- The methods of a Point:
  - At a point: Point.
  - 2 edges: First line and Second line, each with its origin axes.
  - Axis + plane: Line with its origin axes, Plane with its origin plane
    buttons.
- Type and Method are segment buttons. The methods of a Plane take two
  rows: Offset, Angle and Midway, which start from a plane, then 3 points,
  Edge + point and Tangent, which start from the model. An Axis and a Point
  have one row of three. All methods of the Type show at once and never
  more than six, so nobody has to open a list to learn what there is, and
  each is named by what it picks. The tool search finds each by the name
  other programs give it (`ux-core.md` 5.3.1).
- The Base plane row (First plane with Midway) keeps its place under Method
  for Offset, Angle and Midway, and the rows below it change like
  Pattern's.
- Offset moves the Base plane along its normal by Offset (mm, negative
  the other way). Its sketch frame is the Base plane's, moved.
- Angle is the plane through the Axis turned from the Base plane by Angle
  (deg) about the Axis, like Fusion's Plane at angle. At 90° it stands
  perpendicular to the Base plane, and a positive Angle turns it by the
  right hand rule about the Axis, so Flip or a negative Angle turns it the
  other way. At 0° it is the plane through the Axis parallel to the Base
  plane. Angle takes any value from -360° to 360° ("Enter
  -360 to 360 deg, like -30 deg.") and a new Angle datum starts at 45°.
- The Axis field picks like Revolve's (`picking.md`, Axis fields): a
  sketch line, a straight or circular edge, a face's axis, a datum
  plane's normal or an origin axis. An Axis crossing the Base plane (more
  than 1e-6 of its direction along the Base plane's normal) fails the
  step with "Axis: The axis crosses the base plane. Pick an axis parallel
  to it, like an edge of the face." and Pick again.
- The frame of an Angle datum: its x axis runs along the Axis (the way
  Flip points it, laid into the Base plane), its origin is the Base
  plane's origin dropped onto the Axis, its normal is the Base plane's normal turned by the Angle about
  the x axis. So a sketch on it turns about the Axis when the Angle
  changes and moves none of its points along the Axis.
- Midway is the plane halfway between the First and the Second plane.
  - Parallel planes, facing the same way or opposite ways, give the plane
    in the middle: the First plane's frame moved half the distance. Planes
    whose normals lie within 1e-6 radians of the same or the opposite
    direction count as parallel.
  - Planes crossing each other give one of the two planes through the
    line where they meet that bisect the angle between them: the one with
    the First and the Second plane's origins on opposite sides, so two
    faces meeting at an edge give the plane cutting through the corner
    between them. With an origin on that line (origin planes) it is the
    one whose normal is the sum of the two normals.
  - The frame: the normal is the First normal minus the Second for the
    plane between the origins, else their sum, so it leans the First
    normal's way. The x axis runs along the meeting line (the First normal
    crossed with the Second), the origin is the First plane's origin
    dropped onto the Midway plane. So swapping the planes turns a sketch
    on it.
- 3 points is the plane through three points of the model or its sketches:
  corners, sketch points and the centers of round edges and sketch circles
  (`picking.md`, Point fields).
  - The Points field counts up ("2 of 3 points") and ends picking with the
    third. A click on a held point drops it. Picking again into a full
    field replaces a point that is lost, else the newest one.
  - The frame: the origin is the first point, the x axis runs from it to
    the second, and the normal follows the turn from the first over the
    second to the third point.
  - The third point sets Flip so the plane faces up (along Z, else as the
    snaps of a sketch do). From then on the order of the points and Flip
    decide. An edit that moves the points tilts the plane with its front
    ahead, however far, but one that moves a point across the line through
    the other two turns the plane around, and a sketch on it with it.
  - Picking other points for a plane that had three keeps the way it faced,
    also after Pick again and, for an accepted datum, after emptying the
    field. A lost corner or circle counts where it lay when it was picked.
    A lost sketch point left no place, so the order of the points decides,
    and once the field was emptied the plane faces up.
  - Two points at the same place, or three on one line, fail the step:
    "Points: Two of the points are at the same place. Pick another point in
    place of one." and "Points: The three points lie on one line. Pick a
    point off that line in place of one.".
- Edge + point is the plane through a line and a point beside it.
  - Line picks what an Axis field picks (`picking.md`, Axis fields), so an
    origin axis, a sketch line or a cylinder's axis work like an edge. A
    picked Line moves on to Point while that is empty.
  - The frame: the x axis runs along the line, the origin is the point
    dropped onto it, and the plane faces the way that puts the point on the
    positive y side.
  - The second pick sets the Line's Flip so the plane faces up. A line or
    point picked for another keeps the way the plane faced, like with 3
    points. As picks set it, Flip never reads as pressed.
  - The step stores the way a picked edge or face ran, so an edit that tilts
    it past level keeps the front the front, and the dashed arrow of the
    line keeps showing the x axis. An edit that moves the point across the
    line turns the plane around.
  - A point on the line fails the step: "Point: The point lies on the
    line. Pick a point beside it.".
- Tangent is a plane that touches a cylinder along a line.
  - Cylinder takes a round face, inside or out. A flat face, a cone or a
    ball says so in a notice and is not picked.
  - The plane touches the side of the cylinder the Base plane faces, turned
    about the cylinder's axis by Angle (deg, -360° to 360°, 0° for a new
    one), and faces away from the axis. Flip touches the opposite side.
  - The Base plane has to run along the cylinder. A picked cylinder more
    than 45° steep to a Base plane that is an origin plane takes XZ in its
    place, YZ in place of XZ, since the side of a nearly standing one would
    follow from which way it leans. A cylinder picked for one as steep keeps
    the Base plane unless it stands straight on it. Another Base plane
    straight across the cylinder fails the step: "Base
    plane: The cylinder runs straight through the plane it is measured
    from. Pick a plane along the cylinder.".
  - The side follows from the Base plane and Angle alone, so a new
    diameter or a moved cylinder keeps the plane on its side. The step
    stores the way the cylinder's axis ran when it was picked, so Angle
    keeps turning the same way after an edit tilts the cylinder, and
    another cylinder picked for it takes over that way.
  - The frame: the x axis runs along the cylinder, the origin is the Base
    plane's origin dropped onto the touching line, so a longer cylinder
    moves no sketch on the plane.
- An Axis along an edge or face picks its Line like an Axis field
  (`picking.md`, Axis fields): a straight edge or sketch line, the axis of
  a circle, cylinder or cone, the normal of a flat face or datum plane, an
  origin axis or another datum axis.
  - The axis of a flat face stands on its center and always points out of
    the part. A sketch line runs from its start to its end. An edge, a
    cylinder or a cone has no way of its own, so the step stores the way it
    ran when it was picked. An edit that turns it by less than 90° from
    there keeps the axis running that way, one that turns it further
    reverses it.
- An Axis through 2 points runs from the first to the second, Flip the
  other way. They pick like the points of a Plane. Another point picked in
  place of one keeps the way the axis ran, setting Flip where the order
  says otherwise, so Flip never reads as pressed. Two at the same place
  fail the step with the message of a Plane.
- An Axis of 2 planes is the line where they meet.
  - The second pick sets Flip so the axis points up (along Z, else as the
    snaps of a sketch do), and a replaced plane keeps the way it ran.
  - The step stores the way the line ran when the planes were picked, so an
    edit that tilts one plane past the other never turns the axis around.
  - Parallel planes, also a plane picked twice, fail the step: "Second
    plane: The two planes are parallel, so they share no line. Pick a plane
    that crosses the first one.".
- A Point at a point stays on a corner, a sketch point or the center of a
  round edge or sketch circle and moves with it.
- A Point of 2 edges is where two lines cross, also past their ends, so
  two edges of a rounded corner give the corner from before the fillet.
  - A picked First line moves on to Second line while that is empty.
  - Lines passing each other nearer than 0.0001 mm cross. Others fail the
    step: "Second line: The two lines pass each other without crossing.
    Pick a line that crosses the first one." and "Second line: The two
    lines are parallel, so they never cross. Pick another line.".
- A Point of an axis and a plane is where the line crosses the plane, also
  past its ends. One along the plane fails the step: "Line: The line runs
  along the plane, so it crosses it at no point. Pick a line that runs
  through the plane.".
- An Axis draws as a dashed line about the middle of its points or its
  edge, level with the model when it has none, and reaches a little past
  the model. A Point draws as a dot. Both have the color of the outline of
  a datum plane and the eye of their Design tree row, and hide with it.
- A datum axis picks in every Axis field, in the view and by its Design
  tree row, and a datum point in the Points and Point fields of a Datum.
  Turning, moving or editing one moves what is made from it, and a step
  whose datum was deleted fails with "The datum axis is no longer in the
  model. Pick another axis." or "A picked datum point is no longer in the
  model. Pick another point.".
- Every type draws its plane as large as the others, but those through
  points and Tangent draw about the middle of their points or their
  touching line, and larger where these reach further, so the plane always
  covers what it was made from. An Offset datum of such a plane draws right
  over or under it.
- An empty Second plane builds nothing and Accept waits with "Pick the
  second plane.", like each empty field of the other types ("Pick
  three points: corners, sketch points or round edges.", "Pick a point off
  the line: a corner, sketch point or round edge.", "Pick the round face
  the plane touches.").
- The selection seeds the type: one selected cylinder opens Tangent (a
  flat face or datum beside it fills the Base plane), three round edges or
  sketch circles open 3 points through their centers, one straight edge or
  sketch line with one round edge or sketch circle opens Edge + point, a
  selected sketch line or edge the Axis takes (straight or circular) opens
  Angle (a flat face beside it fills
  the Base plane, the line or edge the Axis), two selected flat faces
  open Midway, two round edges or sketch circles open an Axis through 2
  points, anything else opens Offset as without the selection. Corners
  can't be selected before a tool opens, so they seed nothing. A
  Datum the tool search opens with a Method (`ux-core.md` 5.3.1) keeps that
  Method, and the selection fills only its fields. The
  tool's fit on the suggestion bar follows the same type. A new Datum
  opens picking its first empty field, else its Base plane unless the
  selection filled it.
- Switching Method keeps the Base plane and every pick the new method takes
  (points, lines, the Second plane, a round face as cylinder or as Line),
  so three points become an axis through the first two. The other fields
  start empty (Angle at 45°, Offset at the value it had last), the Axis of
  an Angle datum always does, and picking goes to the first empty one. A
  number typed as an expression keeps it for the method that has the number
  too, like the Angle of Angle and Tangent.
  Switching Type picks the method that takes what is picked: Edge or face,
  Edge + point and 2 edges for a line, 2 points, 3 points and At a point
  for points, 2 planes and Midway for planes, else the first one. An undo
  or redo that takes away the field being picked into picks into the first
  empty field of the method it leaves.
- The drafted plane shows while its fields pick, so a pick shows where it
  lands, and never picks itself.
- A picked edge, face or sketch line resolves through stable names and
  repair (`naming.md`): one repaired from its neighbors or position warns
  with Looks right and Pick again, one lost fails the step naming its
  field ("Axis: The axis edge is no longer in the model. Pick another
  axis.", "Second plane: The face this step uses is no longer in the
  model. Pick another plane or face.").
- `DatumPlane` gains `kind` (`DatumKind::Offset`, `Angle { axis, angle }`
  with the angle in radians, `Midway { second }`), left out of the saved
  data when it is Offset, and `DatumChange::SetKind`. So a Datum saved
  before Type existed reads as Offset and saves byte for byte as it was.
- `DatumKind` also has `Points { points, flip }`, `LineAndPoint { line,
  point, along }` and `Tangent { face, angle, flip, along }`, with
  `PointRef` (`Vertex`, `SketchPoint`, `CircleCenter`) for a point. They
  keep the Base plane the dialog last had, which Points and LineAndPoint
  don't read, so it ties them to no step. `along` is `null` for a line
  that always runs one way. They came with modeling version 12
  (`saved-format.md` section 2).
- `DatumKind` also has `Axis(DatumAxis)` with `Line { line, along }`,
  `Points { points, flip }` and `Planes { second, flip }`, and
  `Point(DatumPoint)` with `At { point }`, `Lines { first, second }` and
  `LineAndPlane { line }`. The first plane of Planes and the plane of
  LineAndPlane are the Base plane, the others don't read it. A later method
  is one more variant of either. `AxisRef::DatumAxis` and
  `PointRef::Datum` name the step of a datum axis or point another step
  picks. They came with modeling version 19.
- A datum plane is also where an Extrude or Hole with To face may end
  (`ExtrudeExtent::UpToDatum`, `sketch.md` section 7, `hole.md`), also an
  Angle or Midway datum tilted against the profile, whose end then slants
  along the plane. Deleting it fails those steps with "The end plane is no
  longer in the model. Pick another face or plane." and Pick again on End
  face, and the delete confirm names them like every step using the datum.
- Left out for later: picking a corner before the tool opens, a plane
  tangent to a cone or a ball, and one tangent through a point or an edge.
  An origin plane as the end of To face. Selecting a datum axis or point in
  the view before a tool opens, Project of one into a sketch and a Hole on
  a datum point.

## Start sizes

A new step starts with a size that fits what it was opened on: half the
sketch or face for an Extrude, a tenth of the shortest edge for a Fillet or
Chamfer, or of the model's shortest side while no edge is picked. A Move face
starts with a tenth of that side, a Shell, Thicken or Offset face with a
twentieth. It is rounded down to 1, 2 or 5 times a power of ten in the unit of
the document, inches in a document in inches and millimeters in all others.
A Fillet or Chamfer opened with edges selected starts with a tenth of the room
the faces beside them leave where that is more, so the corner of a 60 x 30 mm
plate 4 mm thick starts with 2 mm. It starts no larger than those faces allow: on a wall 2 mm thick with 1 mm, also when the last
one was accepted with 5 mm. The edges tangent to the selected ones count too,
up to 12, so a wall with round ends 2 mm thick starts with 0.5 mm, half of it
for each side. More than 12 selected edges are not measured.
Opened first, it keeps the size its dialog shows when an edge is picked.
Where nothing gives a scale it is fixed:

| Size | mm, cm, m | in |
|---|---|---|
| Extrude depth | 10 mm | 0.5 in |
| Fillet radius, Chamfer distance | 1 mm | 0.05 in |
| Shell thickness | 0.1 mm | 0.005 in |
| Hole diameter, half its depth | 5 mm | 0.25 in |
| Coil diameter, pitch, section | 20, 5 and 2 mm | 1, 0.25 and 0.1 in |
| Distance of a sketch Offset | 5 mm | 0.25 in |
| Spacing of a sketch pattern | 10 mm | 0.5 in |
| Sketch fillet and chamfer | 2 mm | 0.1 in |

Fillet, Chamfer, Shell, Thicken, Hole and Lid start with the sizes last accepted
since the app started, a Hole also with the type and thread and through all like the
last (`hole.md`), and a Thread with the play. Documents in inches and all others remember their own, as a
round size of one is none in the other. A linear pattern spreads its copies
in whole millimeters or twentieths of an inch.

## Undo

- Undo inside a draft steps the draft's own history, Accept (Finish for a
  sketch) makes the whole draft one undo step.
- Undo right after Cancel opens the draft again as it was: a sketch in
  sketch mode with everything drawn since it opened, a step dialog with its
  values and picks, an Assembly Insert, Move or Joint dialog, and undo
  inside it steps its history as before. The tip of Undo reads "Undo
  cancelling Sketch 2 (Cmd+Z)", its notice "Undid cancelling Sketch 2".
  The dialogs of a Drawing are the exception, a cancelled one is gone
  (`drawings.md`).
- Cancel keeps a draft only when it has something to undo inside it. So
  Esc on a tool opened by mistake, or Cancel on a draft undone back to
  where it opened, leaves Undo as it was.
- A draft Undo opened again and cancelled again without a change since
  keeps nothing, so Cancel, Undo, Cancel, Undo opens it once and then
  undoes the change before it. Changed further and cancelled, it is kept
  again.
- The tab keeps the cancelled draft until the project's history moves (a
  change, an undo, a redo or a merge, in any document of the project,
  hiding and showing don't count), the tab opens another draft or the tab
  closes. After that Undo undoes the last change as before. A draft that
  edited a step, joint or placement opens again as that edit.
- While Section, Measure, Flat pattern, Export or an Assembly's Insert picker is open,
  Undo undoes the last change as before.
- Redo after it is the reopened draft's own Redo, so it doesn't cancel the
  draft again: Cancel does.
- A part drag or a press on a part that opened Move and ended without a
  move in an Assembly, and a selection handle drag released at zero in a
  Part, close their draft without keeping it.
- The history group is labeled `Document` in model mode and in an
  Assembly, with Export and 3D print (in an Assembly greyed while a dialog is
  open), and `Sketch` with the sketch's own history in sketch mode.
  `History::undo_name` and `redo_name` name what the tips of Undo and Redo
  reach, and the tips read plain while a draft is open.
- A greyed Redo in an open dialog says to press Accept or Cancel first
  while the document has a change to redo, else it reads "Nothing to redo".
- Outside a draft the tips of Undo and Redo name the step or change they
  reach ("Undo Extrude 1 (Cmd+Z)", a rename of a step, part, parameter,
  joint or the document "Undo renaming to Bracket", a deleted step "Undo
  deleting Extrude 1", a step moved in the Design tree "Undo moving
  Fillet 1", a suppressed step "Undo suppressing Extrude 1", several at
  once "Undo deleting 3 steps" or "Undo suppressing 3 steps", a folder
  "Undo grouping Bolt holes", "Undo ungrouping Bolt holes", "Undo moving
  Bolt holes" and "Undo suppressing Bolt holes", a
  parameter of a Part or an Assembly added or set "Undo setting width to
  32 mm" with its value as its row shows it, in an
  Assembly "Undo inserting Leg 2", "Undo moving Leg 2", "Undo grounding
  Leg 2", "Undo turning Revolute 1", "Undo moving Leg to its own
  document" and "Undo deleting Leg 2", the name of a deleted part or joint
  kept from its delete in this run of the app,
  `Project::history_changes_in`).
- An undo in the middle of a line chain moves the chain's end back to the
  last of its points left, else restarts the chain
  (`ToolState::forget_missing`). Whatever else takes away a point a shape
  starts from (Delete, Cancel, another person's change) does the same.
- The notice of an undo or redo of a parameter names it like the tip
  ("Undid setting width to 32 mm", "Undid deleting width").
- A sketch with nothing of its own to undo greys out Undo, and Ctrl+Z only
  shows a notice.
- With nothing left to undo or redo, in a document or on the Projects page,
  the buttons, keys and gestures change nothing and write nothing into the
  project.

## Previews

- A previewed draft draws what it adds green and what it removes red, both
  translucent.
- Extrude, Revolve, Sweep, Loft, Coil, Gear, Rib, Lid, Contour flange, Flange,
  Convert to sheet, Thicken, Pattern, Hole and Combine record their tool, every
  other step (Fillet, Chamfer, Shell, Draft, Move, Delete face, Offset face,
  Scale, Move face) records the difference of the body before and after it.
  When those volumes don't add up its faces are tinted instead. The volume of
  a freeform body (a loft, a sweep) is only known to about 1 in 10,000, more
  than a small rounding on it holds, so there the difference counts when it
  holds every face the step made, to within 1 % of its area.
  The faces of a Thread are always tinted, since what it removes would cover
  it (`thread.md`).
- The difference leaves out a solid that takes a face the step only trimmed or
  left as it was, so a cut that goes wrong in the kernel doesn't tint the
  whole body.
- The removed volume and its edges also draw faded where the model hides
  them, so a pocket's depth shows from outside.
- While a handle drags, the faces are tinted and the difference shows on
  release.
- The walk also records where the drag handle on the step's first number
  sits (`ToolPreview::handle`).
- The Parts panel lists the parts the previewed step makes, also while
  editing a step, unless it adds more than once like a pattern's copies.
- Fillet, Chamfer, Flange and Convert to sheet keep their preview on while their
  Edges field picks, and so do a Hole's Centers and From edges, a Sweep's Path,
  a Thread's Faces, a Pattern's Steps and Bodies and all fields of a Datum
  (`edge-pick-preview.md`).

## Pattern and Fillet specifics

- Pattern copies steps or whole bodies (the dialog's Copy switch).
  Bodies are picked by any of their faces or their row in the Parts panel,
  and a picked body highlights whole. A body row selected before pressing
  Pattern opens it on that body. Copied bodies fuse into the model unless
  New body is on. Switching the pattern type keeps the Steps or Bodies
  field picking.
- The first step picked into a new Linear pattern chooses its Direction and
  Spacing so the copies fit on the body (`size_to_first_pick`). A
  Direction the user chose or flipped stays, and only the Spacing is fitted
  along it (`fit_directions`), and so does a Direction 2. Once the user typed
  a number, a picked step changes neither. Another pattern type starts over.
- `Second direction` repeats the row of a Linear pattern in more rows. It
  starts with 2 rows across the Direction, in the plane the first step was
  drawn on, spaced to fit the body (Bodies: with a gap of half the body), and
  has its own `Direction 2`, Flip, `Count 2` and `Spacing 2`. The first row
  comes first in the numbers of the instances. Picking one direction
  on the line of the other moves the other to the origin axis across it, in
  the plane the step was drawn on (`pick_direction`). A direction the user
  picked in this dialog, or an edge or line of the model, stays where it is,
  and two along the same line fail with "Both directions run the same way. Pick another line for
  Direction 2.".
- A Pattern whose picked step was deleted fails with "A picked step
  was deleted. Pick the steps again.", one whose step now comes after
  it with "A picked step is no longer before the pattern. Pick the
  steps again.", both with Pick again on Steps. The walk only sees
  the part, which no longer holds a deleted step, so the deleted message
  can't name it.
- A Pattern makes at most 10,000 instances, the original counted
  (`MAX_COUNT`). Count says "Enter a whole number from 2 to 10000, like 3."
  past it, and a Pattern whose expression or saved count is larger fails
  with "Enter a count of 10000 or less." Two directions count together:
  "Both counts make over 10000 instances. Enter a smaller count.", and "Enter
  counts that make 10000 instances or less together." on the step. A Pattern of a Pattern can still
  ask for more in total, which Stop ends (`pending-nodes.md`).
- Pattern copies the change to the body from before the first picked step
  through the last one in the Design tree. It names each unpicked step in
  between that also changes the material: "Pattern also copies Hole 2. Pick
  it too, or use separate patterns to leave it out." A sketch, a failed step
  or a Split in between gives no such warning, nor does a step whose change
  a later one took back, such as a boss that was cut away again. To tell,
  Pattern looks at a few points beside the faces a step made, which takes
  little time on a large body. So a step that left no face of its own gives
  no warning either, such as a hole drilled before a wider one on the same
  spot. The warning waits for the release of a dragged handle.
- A Pattern whose picked step failed names it: "Hole 1 failed, so
  Pattern 1 can't build." without Pick again, since the step is what
  needs the repair. When another picked step still gives something to
  copy, it copies that and warns "Hole 1 failed, so Pattern 1 copies only
  the other steps.".
- A Pattern whose picked steps change nothing names the first Hole or cut
  among them: "Hole 1 removes nothing, so Pattern 1 has nothing to copy.
  Edit Hole 1 so that it reaches the body." Without one it says "The picked
  steps add or remove nothing to copy. Pick other steps."
- New fillets and chamfers start with an empty edge list and stay inert
  until edges are picked.
- A Pattern copy that lies wholly inside the body adds nothing, without a
  line, since the body already fills its place.
- A Pattern copies the material a cut or Hole removed. Where the body reaches
  further out at the end of a copy than at the original, as beside a hole
  through a curved wall, that would end inside the body. Such a copy cuts with
  the whole tool instead, as long as an Extrude, Revolve, Sweep, Loft or Hole
  made it, so a hole that goes through goes through there too. The other
  copies stay copies of what was removed, and a body that rests on the one
  that was cut stays whole. Where a later step closed the original, as a layer
  joined over it does, its copies end there too.
- The whole tool stays out of it when it stuck out sideways at the original.
  So a notch drawn over the rim of a plate stays as narrow as the notch when
  it is copied inward, also on a plate with a Chamfer, a Fillet or a slanted
  side. It also stays out where it would end inside the body, so a hole to a
  depth copied in front of a post ends at the post. `All` goes through the
  post.
- A copy that still opens nowhere or only partly, like a pocket copied under a
  raised step or that notch behind a chamfer, warns "Instance 3 stays covered
  in places, as the body reaches further out there than at the original.". A
  cut copied together with a Fillet, a Chamfer or another step has no tool
  for all of it. It gets the same warning, and the Pattern fails when a copy
  would be a closed hollow: "Instance 2 would be a closed hollow, as the body
  reaches further out there than at the original. Pattern only the cut,
  without the other steps.".
- A copy of a cut whose faces are freeform, like a cut with a Fillet in a wall
  revolved from a spline, counts only once the body lost all of the copy and
  nothing else. The piece the original cut removed can have a broken face
  even when its volume is right. In that case the kernel works out the piece
  again before copying it. For both the piece and the cut it retries with
  faces up to 0.001 mm apart taken as touching. A tiny change on a large
  body can be hard to measure, so a last try checks the whole Pattern.
  If the volume can't come from the copies or a valid body becomes invalid,
  the Pattern fails and leaves the body as it was: "The pattern copies could not be combined
  with the body. Try another spacing or count.".
- A Pattern copy that lands on its original adds nothing and shows an info
  line: "The mirrored copy lands on the original, so this adds nothing.",
  "Every copy lands on the original, so this adds nothing." when all copies
  do, else "Instance 3 lands on the original." (or "Instances 2, 4 land on
  the original.").
