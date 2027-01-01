# Goals in the tool search

Scope: the goals the tool search finds beside the tools, such as "Make a lid
for a box", and the card that says how one is reached.

Builds on: the tool search (`ux-core.md` 5.3.1), the corner of the lesson
card and the ring of `Show me` (`lessons.md` section 4) and framing
(`framing.md`).

## 1. What it is for

- A newcomer knows what they want to have, not what the tool for it is
  called. "hinge", "nut" and "spring" are the name of no tool.
- A goal is a title, the words somebody types for it, and two to five short
  steps that name the tools and buttons as the app labels them.
- A goal is not a lesson. Nothing is checked, ticked or counted. The card
  only says what to do, and the user works as always.

## 2. Finding a goal

- The rows of the search are the tools found, then the goals found under the
  small heading `How do I`. A row holds the title and, below it, the first
  three tools the goal uses, if it uses any. A press on it or Enter closes the search and opens
  the card.
- The empty field says `Find a tool, or what to make` over the view and
  `Find a tool or guide` in the gallery. The tip of
  the Search button says `Find a tool or a how-to (Space)`. Nothing found says
  `No tool or goal like this`.
- The words typed are compared with the words of the title and the goal's
  other words, ignoring case. A typed word fits a word that starts with it,
  and one it only adds an ending of up to three letters to ("holes" finds
  hole, "printing" finds print). A word of one or two letters fits only
  the same word, such as M3.
- Small words say nothing about the goal and are passed over: how, do, I, a, the,
  make, for, two and others the text file lists. These alone find no goal.
- Goals that fit the most of the typed words are listed, and no others.
  So "hole for a wooden shelf" still finds the hole. Those with every fitting
  word in the title come first, the rest follow in the order of the file.
- Goals of the other kind of document are found too, after those of the one
  on screen, since a newcomer types "hinge" in a Part.
- When the title of a goal found holds every telling word typed, the tools
  the text doesn't name (`ux-core.md` 5.3.1) come after the goals, under the
  heading `Other tools`. So "text" lists the Text tool, then "Put text on a
  part", then App settings, which only has a text size.
- A typed search shows at most eight rows. Goals take at most five of them and keep up to three
  when many tools are found, so a tool typed by its name stays where it was.
- The first tool that can run is highlighted, else the first goal. So
  Space, a tool's name and Enter still run the tool.
- Open Search over the view to browse every guide before typing. Those for
  the current document come first, in the order of the file. Scroll the
  list or move through it with Up and Down. Enter opens the highlighted
  guide. Typing searches tools and goals as usual.
- In the gallery, including `More` on a phone, the empty field keeps the
  tool tiles below it. `Guides` beside the field opens the list over the
  view. On touch the keyboard stays down until the field is tapped.
- While a tab shows an earlier state in History no goal is listed, since
  nothing can be built there.
- The guides for 3D print, Measure and Section start by asking for a Part
  or Assembly, since they also show up on a drawing sheet.
- `Print a part` leads to `3D print` (`print.md`). Its last step is for
  people without a printer: Export, with an STL or 3MF file for a print
  service. It names STL for older slicers too.

## 3. The card

- It takes the corner of the lesson card: 260 px wide at the right under
  the view cube and its `View` button or beside the cube in a low window, on
  a phone at the left under the sketch's chip and its prompt. It never
  covers a dialog, a sheet, the suggestion bar or the view cube, narrows
  beside a floating dialog, and its text scrolls where little height is left.
  It folds where the lesson card does and makes room for prompts and notices
  like it (`lessons.md` sections 4 and 4.1).
- It holds the title and the numbered steps, all of them at once, so
  somebody who knows the first ones can start in the middle.
- One goal is open at a time. While it is open a running lesson or the offer of
  one waits behind it.
- It stays while the user works, also over a sketch, a dialog and on other
  document tabs, until its cross closes it. Another goal
  chosen in the search replaces it. It takes no keys. It hides on the
  Projects page and in History, and comes back after.
- On a phone it opens unfolded. A touch beside it, a tap on its title and a
  sheet that opens fold it to a line with the title, and a tap opens it again.
- It counts as covered for framing (`framing.md`), so the part is framed
  beside it, except on a phone. It does so in a sketch too, unlike a lesson's
  card, since it is as high there as anywhere else.
- The steps are for the pointer used last: click, or tap.
- They are for the window too. On Compact and Phone, where the side panels are a
  drawer and no tab strip shows, a step that names either says how to get there:
  "Tap the round button at the bottom left, then the hole in the Design list."

### 3.1 Showing a tool

- The tools and buttons in the steps are small buttons. A press draws the ring of
  `Show me` around the control of that name and scrolls it into view. The next
  press anywhere ends the ring. The press only shows it, it runs nothing, so
  a user learns where the tool lies.
- A tool is looked for in the toolbar, the tool gallery and the suggestion bar
  alone, since a dialog may call a number the same, such as Offset. Any other
  name is looked for on the whole page.
- A button comes before a field of the same name in its dialog, such as
  `Angle`. Of the tab strip only `Projects` counts, since the document tabs
  hold names the user gives.
- On a phone most tools lie behind `More`. The press then opens the tool
  gallery and draws the ring there, also for a tile the suggestion bar has
  no room for. A name of the side panels opens these when they are hidden.
- `Undo` gets its ring around the round arrow at the bottom of a phone.
- On Wide the ring points straight to `History` beside Redo. On smaller
  screens it leads to `History` through the document menu, the same route
  `New drawing` takes on every screen. The ring points to the panels button
  if the panels are hidden, then to the document name, then to the menu
  entry. Each press advances the ring. A press elsewhere ends it.
- A variant under the arrow of a tool, such as `Center rectangle`, gets
  its ring in the tool gallery, which shows every variant.
- Closing the gallery, the panels or the dialog the control lies in ends the
  ring.
- When no such control exists now, such as a sketch tool without an open
  sketch, a line under the steps says that it shows up along them, always in
  sight and without moving the names above it. Where the card is less than
  200 px high the line scrolls with the steps, so a step still shows. The line
  goes once the control is on the page or another name is pressed, and it
  doesn't show in the other kind of document, where the line of 3.2 says what
  to do.

### 3.2 What comes first

A goal starts somewhere: in a Part, in a Part with a solid or with two bodies,
in a sketch, in an Assembly, in an Assembly with two parts or in either kind of
document. When the user is somewhere else as the card
opens, a line above the steps says what to do first:

| The user is | The line says |
|---|---|
| in the other kind of document | where that kind is made or opened |
| in a dialog of a step | to accept or cancel it |
| in a new sketch that waits for its plane | to press `Done`, which ends it |
| in a sketch, for a goal outside of one | to finish it |
| not in a sketch, for a goal inside of one | how to open or start one |
| in a Part without a solid, for a goal that changes one | how to get a solid |
| in a Part with one body, for a goal that takes two | how to make the second |
| in an Assembly with fewer than two parts, for a goal that takes two | how to insert each missing part |

The line goes for good once the start is reached, since the steps
themselves open dialogs and sketches. Only the line about the kind of document
comes back whenever the other kind is on screen. A part edited in place counts
as its Assembly.

A new sketch that waits for its plane is the middle of the first step for a goal that begins
with `Sketch`, so no line about it shows there. For a goal that starts inside of
a sketch the line says to pick the plane.

## 4. Texts

- All goals lie in `crates/cadara/assets/goals/en.json`, in the order the
  search lists them. A goal is one entry:

  ```json
  {
    "title": "Round an edge or a corner",
    "words": ["fillet", "smooth", "soft"],
    "start": "solid",
    "steps": ["Click the edge.", "Click [Fillet] and set the Radius.", "Click [Accept]."]
  }
  ```

- A step or a line that reads differently on Compact and Phone holds both texts,
  `{"text": "Click the body in the [Parts] list.", "small": "Click the round button
  at the bottom left, then the body in the [Parts] list."}`.
- `[Fillet]` names a control. `start` is `part`, `solid`, `bodies`,
  `sketch`, `assembly`, `parts` or `any`. A step says "Click", which reads
  "Tap" for a finger.
- A name that is no tool has to be in the list `buttons`, or in
  `panels` when it lies in the side panels.
- `crates/cadara/tests/goals.rs` checks that every tool a goal names is in a toolbar of
  the kind of document it starts in, that every other name is listed, that no two goals share a title,
  and that each has two to five steps. It also opens the dialogs in a wide window and on
  a phone and asks for a ring around every name, so a renamed tool, button or panel fails there.
- A step says only what works when it is followed to the letter. Some that
  are easy to get wrong: the Depth comes before `Flip`, since a number typed
  after it points the Extrude outward again, a screw or nut is chosen after the
  type of the hole, and a Sweep needs its corners rounded, which the sketch's
  Fillet does more surely than an arc drawn by hand.
- A goal teaches the tool made for it, such as `Lid` for a lid and the Hexagon
  of `Hole` for a nut, not the sketch that gets there too. A new tool goes
  into the goals it shortens.

## 5. What is saved

Nothing. The open goal is gone with the app.

## 6. Decisions

- A tool called like the text always comes before the goals. The search is
  used by its first row and Enter, and that must not change for people who
  know the tools. A tool with the text only somewhere in a search word gives
  way to a goal called like it, since that goal is what was asked for.
- Steps are not ticked. A goal starts from whatever the user has, so the
  app can't know which step they are at.
- A tool's name shows the tool and doesn't run it. Several tools need a
  selection first, and running them early would leave the user in a dialog the
  next step doesn't describe.
- Goals of the other kind are found, with a line on where to go. Finding
  nothing for "hinge" in a Part would say that the app can't do it.
