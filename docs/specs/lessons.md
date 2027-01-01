# Guided lessons

Scope: the lessons that lead a user through making a part or an assembly:
who is offered the first one, the Learning Center that lists them, the card
that shows the steps, when a step is done, and what is saved.

Builds on: the gestures, the suggestion bar and the screen sizes
(`ux-core.md`), sketching (`sketch.md`), framing (`framing.md`), document
kinds and the workspace boundary (`document-kinds.md`) and the library
state (`saved-format.md` section 9).

## 1. A lesson is an ordinary document

- A lesson runs in an ordinary document and shows as a card over it.
  Nothing of it is in the project, its history, an export or a session.
- The card looks at the document, not at the clicks. Any tool, any size and
  any order that gives the result of a step ticks it.
- Five lessons exist, and each can be taken without the ones before it:

| Lesson | Makes | Teaches |
|---|---|---|
| Key tag | a plate of 60 x 30 x 4 mm with a hole and two round corners | sketch, extrude, fillet, changing a step |
| Shelf bracket | an L with 60 mm legs, 4 mm thick and 20 mm wide | a parameter, a rule, dimensions |
| Wall plate | a hollow plate of 80 x 40 x 10 mm with three holes and an opening | Shell, Hole, Pattern, a sketch on a face |
| Knob | a turned knob with a broken edge and a shaft hole | Revolve, an axis, Chamfer |
| Hinge | an Assembly of two leaves that swing on a pin | Insert, grounding, a Revolute and a Rigid joint, dragging a jointed part |

- The hinge places two Parts of ordinary steps, `Hinge leaf`, half a
  hinge, and `Hinge pin`, which `Start` puts beside the lesson's Assembly.
  A second leaf turned over fits on the first: closed the plates lie 2 mm
  apart, and they swing open to flat without cutting into each other. The
  pin fills the bore of both with 0.2 mm of play around it. It stands on
  its head, so the ring that lands on the hinge faces up where it is
  placed, and the picks are the same as for the leaves.
- The minutes a lesson says it takes were computed from its texts and
  clicks, not measured.

## 2. The offer

- The first launch, the one that adds the example project, turns the offer
  on. A projects folder from before the lessons never gets one.
- An empty Part then shows a small card at the top right: "New here? Make
  a key tag in about 5 minutes.", with `No thanks` and `Show me`. It shows
  while the part has no step and no draft, not on an Assembly, not in
  History and not while a part is edited in place.
- It goes for good on `Show me`, on `No thanks`, and once this user
  finished a sketch without it. A sketch in any project but the bundled
  example counts, so nobody who already drew one is asked. In the example
  only a sketch in a part the offer showed in counts, so looking at one of
  its own sketches keeps the offer.
- A session of the debug driver starts without the offer
  (`msg lesson:offer` turns it on), so scripts and tests see no card they
  did not ask for.

## 3. The steps

The key tag:

| Step | Done when | Also counts |
|---|---|---|
| Start a sketch | the part has a sketch, also the one being drawn | any plane, `Sketch` in the toolbar |
| Draw the outline | a sketch has a closed shape | lines, a circle, a polygon |
| Add a hole | a shape has an opening, or the solid has a hole | a Hole step, an Extrude that cuts |
| Make it solid | the part has a solid | Revolve, Sweep, Loft, Coil |
| Look around | the camera turned 8 degrees, a short drag | the view cube |
| Round two corners | the solid has a Fillet or Chamfer | a fillet in the sketch, once it is solid |
| Change the width | the first solid's sketch got another longer side | a drag, a parameter |

The shelf bracket. `Start a sketch`, `Draw an L` and `Make it solid` are done
as in the key tag, any closed shape counts as the L.

| Step | Done when | Also counts |
|---|---|---|
| Name a size | the part has a parameter | any name and value |
| Make a rule | a sketch keeps two lines equally long | any two lines |
| Set the length | a sketch has a dimension that sets a size | a rectangle drawn with typed sizes, a radius |
| Use the name twice | two sizes read one parameter | sizes of steps, a parameter made from it |
| Change one number | the parameter the most sizes read got another value | |

The wall plate also starts with a sketch, an outline and a solid. On
Compact and Phone, Hollow it out names `More` before `Shell, face open`
because the bar shows only three suggestions.

| Step | Done when | Also counts |
|---|---|---|
| Hollow it out | the part has a Shell | any open faces |
| Drill a hole | the part has a Hole step or an Extrude that cuts | not a hole drawn in the outline, which no tool can repeat |
| Repeat it | a Pattern or Mirror makes a copy | a Hole step at several points, a pattern in a sketch |
| Sketch on a face | a solid or cut is made from a sketch on a face | any face, adding instead of cutting |

The knob, which starts with an upright sketch and half the outline:

| Step | Done when | Also counts |
|---|---|---|
| Turn it around | the part has a Revolve | any axis and angle |
| Break the edge | the solid has a Fillet or Chamfer | any edge |
| Drill the shaft hole | the solid has a hole | an Extrude that cuts |

The hinge:

| Step | Done when | Also counts |
|---|---|---|
| Place the first leaf | the assembly has a part | any part, also one made in place |
| Place two leaves | it has two | |
| Join them | a joint lets a part turn | Cylindrical, any two snaps |
| Place the pin | it has three | |
| Put the pin in | joints hold three parts together | any joint, any snaps |
| Swing it | the first such joint got another angle | a typed Angle |

- Grounding has no step of its own: the first part is grounded as it is
  placed, so the text of the second step says what that means.
- A Rigid or Slider joint leaves `Join them` open, and the text then names
  it and says how to make it Revolute. With too few parts to join, or no
  joint that turns, the text says so and that the step can be skipped.
- The pin goes in after the leaves are joined, with the Rigid joint the
  dialog starts with, so the lesson shows both: a joint that lets a part
  turn and one that holds it. The swing comes last, with the whole hinge.
- Every step but `Look around`, `Change the width`, `Change one number` and
  `Swing it` asks the document as it stands, so Undo opens it again. Those
  four stay done once reached, since what shows them passes.
- A step's dialog counts once it is accepted, a sketch while it is drawn.
  A step that failed to build or is suppressed does not count, and neither
  does a part or joint that fails in an assembly.
- A circle added to the sketch after its Extrude does not count as a hole:
  the solid does not have it. The text then names the Hole tool.
- The camera turning on its own when a sketch opens or closes is not
  looking around. `Change the width` compares sizes once the sketch is
  finished, with the size the solid was made at. Without a solid it forgets
  that size, so making the solid again from another outline is no change.
  `Change one number` compares the parameter's value the same way.
- The step on screen is the first open one after the last step the part
  meets, so the card never sends anybody back in the middle. The four
  steps that stay done are not passed over that way.
- In History (`history.md`) no card shows and nothing is ticked. Back in
  the present the lesson goes on where it was.
- `Skip` goes on without the step. Steps left open come up once more after
  the last one, with a line saying so, and a second `Skip` ends them.
- With steps still open, the last card says `End of lesson` and explains
  how to finish or start again. With all steps done it says what was learned
  and what everybody can do with the part: `Export` makes a file to share, to open in another program or to
  send to a print service. Then it names `3D print` for those who have a 3D
  printer. `Done` ends the lesson.

## 4. The card

- It is 260 px wide, at the right under the view cube and its `View`
  button, or beside the cube in a window lower than 560 px. It holds the lesson's name, a mark for each step, the step and
  its text. `[Rect]` in a text draws as a small button and names a control
  as the app labels it.
- The text is for the pointer used last: clicks and keys, or taps
  (`ux-core.md` section 6.1).
- Where the text would not fit, a line above it says what to do first:
  open the sketch again, close the gap in the shape, leave the sketch, or
  open the Design, the Parameters, the Parts or the Joints list while its
  panel is closed. A step with nothing left to do has no such line.
- The text goes on through the dialog of the tool it names. With another one
  open, such as Extrude after `Finish and extrude` in the knob, a line above
  the text names that dialog and says to cancel it.
- A placed part whose document was deleted counts as no part. While the
  text says to insert one, a line above it names that row to delete first.
- While something is selected the suggestion bar offers other actions. If the
  page then shows no control the step names, but the bar would once nothing
  is selected, a line above the text says to click an empty spot first.
- The text names the sketch and its longer side as the part has them now.
  An outline drawn without typed sizes has no number to click, and the text
  then says to drag a side.
  Once the sketch is open to change the width, the text goes on from there.
  A parameter, its value and the hole to repeat go by the names and numbers
  of the part too.
- A step with several parts, such as `Sketch on a face`, says the next one:
  pick the face, draw and cut, or cut with the sketch already finished.
- On a phone, where the bar holds few tools, the text names `More` before a
  tool that is only behind it. After `Finish` in the knob the bar holds
  `Revolve`, so the text names it alone, and names `More` only once the bar
  shows other actions.
- With no hole to repeat, or no size that reads a parameter, the text says
  so and that the step can be skipped.
- While a dialog is open and in every sketch the card is short: the number
  and title of the step and its text. It narrows beside a floating dialog.
  The number stands alone while `Show me` is beside it.
- On a phone it is one line at the left under the sketch's chip and its
  prompt, `2/7 Draw the outline`. A tap opens it, and a touch on the view or
  a tap on its title folds it again. So does a sheet that opens, which leaves
  the part no room beside the card. A window narrower than 1280 px and lower
  than 560 px, such as a large phone held sideways, folds the card as well.
- It never covers a dialog, the suggestion bar, a sheet or the view cube.
  Where little height is left its text scrolls. Menus and the tool gallery
  draw above it, and so does the drawer on a tablet.
- On a phone the open drawer would cover it, though a step may ask to look
  through its lists. There the card lies open under the lists, and with the
  phone held sideways beside them. The lists keep at least half of the
  drawer. Once the drawer closes the card is as it was before.
- The card counts as covered for framing (`framing.md`), so a part is
  framed beside it. In a sketch and in a window lower than 560 px it
  doesn't, so it never moves the drawing or takes the little room there is.
- On a phone the view leaves the room of the open card free once a sheet
  closes and with Fit, also while the card is folded. So the next step can
  be read without covering the part, and opening the card moves nothing.
- `Show me` beside `Skip` or `Done` scrolls to the control the text names and
  draws a ring around it, or around the `more` button of its group when the
  tool left the toolbar's row (`ux-core.md` 5.3), or around the `More` of a
  phone's tool strip when the strip doesn't have it. Pressing it again goes to the next one the text
  names, starting over with another step or text. The next press anywhere
  ends the ring, and the link is only there while the page shows such a
  control.
- The ring lies on the outline of its control and reaches 2 px out of it, so it
  touches no other control and not the frame of the panel.
- The ring follows its control without scrolling to it again, so the user can
  look at the rest of the page. A tool comes before a step or part the
  user gave the same name. The names in the suggestion bar and on the tabs
  and the title of a dialog never get a ring, and a greyed button of its
  footer only while the page shows nothing else the text names.
- A control that the suggestion bar repeats from the toolbar gets its ring in
  the toolbar, where the text says it is, and in the bar only while the
  toolbar doesn't show it.
- It takes no keys while the keyboard's ring is elsewhere: Enter and Esc keep
  their meaning. F6 and Tab reach it as a part of the page (`ux-core.md` 6.5),
  and Esc hides it while the ring is in it. The offer stays on Esc.
- Its cross hides it. The title menu then has `Show lesson`.

### 4.1 Who moves

One rule holds for the card of a lesson and of a goal, open or folded, at every
size of window: what the app says about the work in hand keeps its place, and
the card makes room (`lessons/around.rs`).

| Hint | The card |
|---|---|
| The prompt under a sketch's chip on a phone, such as "Pick a plane or a flat face in the view." | lies under it, and moves up again once the prompt goes |
| A notice, the notice of a long build or the banner of a file error at the bottom | ends above it |
| The words and buttons in the middle of an empty Assembly | ends above them |
| The prompt and status of a dialog or sheet | lies beside or above the dialog, as before |

- It makes room only for what lies above or below it, so on a wide window a
  notice in the middle leaves it as it is. Its text scrolls in the height that
  stays, and it keeps at least 96 px. Where a notice leaves an open card less
  and the card folds, it shows its line until the notice goes.
- The value box of a handle is the exception, since it moves with its handle
  anyway: it keeps clear of the card like of a panel (`ux-core.md` 2.4,
  `Layout::card`), also in a sketch and on a phone, where the view is not
  framed beside the card.

## 5. The Learning Center

- The Projects page shows each lesson as a card with its name, a line on
  what it makes, a drawing and about how long it takes. The section is the
  last one, and the first one while the offer is on.
- On the desktop the last card is `Work with an AI assistant`. It is no
  lesson: `Connect` opens the box of the assistants (`mcp.md`).
- `Start` makes a Part, for the hinge an Assembly, with the lesson's name,
  such as `Key tag`, in the project `Lessons` of Personal, opens it and
  starts the lesson. The project is made the first time. A
  project of that name the user made stays theirs, and the lessons get
  `Lessons (2)`.
- The part of a lesson shows millimeters whatever unit new documents use,
  as its texts give their sizes in them.
- The next `Start` puts `Key tag 2` in the same project, also after the
  project was renamed or moved. Once it was deleted, `Start` makes it anew.
  A second hinge places the `Hinge leaf` and `Hinge pin` the project has.
- Undo on the Projects page takes the document back, for the hinge with its
  leaf and pin.
- `Continue at 5/7` opens the part the lesson was left in, wherever it
  lies, and shows a hidden card again. With several under way it is the one
  started last. When no document of the project is named `Hinge leaf` or
  `Hinge pin`, because it was deleted or renamed, the hinge gets a new one.
- Once finished the card says `Finished` and `Start again`, which makes a
  new part. While a new attempt is under way the card shows the time
  estimate and `Continue`. The earlier completion stays on record.

## 6. What is saved

- `lessons` in the library state (`.library/state.json`) holds the offer,
  the lessons under way and the finished ones. No project changes and no
  format version.
- A lesson under way names its project, document and data, the steps that
  stay done, the skipped ones, the step last shown, the size, value or
  angle `Change the width`, `Change one number` and `Swing it` compare with,
  and whether it is hidden. Everything else is read from the document, so
  closing the tab, the app or the browser loses nothing.
- The project new lessons go into, relative to the projects folder.
- Lessons and steps are saved by id. One this build does not know is kept
  and not shown.
- At most 10 lessons are under way, the oldest goes.
- Renaming or moving the project takes its lessons along. Deleting the
  document or the project ends them, and Undo of the delete does not bring
  them back.
- Two windows both show the card. Each change reads the file again and
  replaces only what it changes.
- In a folder that can't be written the lesson runs on, and what it saves
  lasts until the app closes.

## 7. Texts

The last card of a Part lesson explains autosave. Only the save status
can say whether the latest changes are on disk.

- The texts lie in `crates/cadara/assets/lessons/en.json`, by lesson and
  step, one for mouse and touchpad and, where tap for click is not enough,
  one for touch.
- `crates/cadara/tests/lessons.rs` plays the key tag and
  `crates/cadara/tests/more_lessons.rs` the other lessons, with real clicks
  and keys on a desktop and with taps on a phone. They use every control the
  texts name, also those for an outline without numbers, a solid without its
  hole and a sketch already finished, so renaming or moving a tool a lesson
  needs fails there.
